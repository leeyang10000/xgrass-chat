// xgrass CUA live preview helper (Windows 10 1809+ / Windows 11).
//
// Captures one authorized HWND with Windows Graphics Capture, scales it with
// D3D11 to the requested long edge, encodes the newest frame as JPEG with WIC,
// and writes length-prefixed frames to stdout. Continuous pixels never pass
// through JSON or the webview IPC: only metadata and the JPEG bytes travel over
// this private child-process pipe. The helper is derived from the public
// Windows.Graphics.Capture and Direct3D 11 APIs; it contains no upstream
// proprietary SDK code and no input/screenshot functionality.
//
// stdout message: [type:u8][length:u32le][payload]
//   type 1 = UTF-8 JSON control/ready/error
//   type 2 = [width:u32le][height:u32le][jpeg bytes]
// stdin command: one JSON object per line: {"method":"resize","maxEdge":360},
//   {"method":"visible","visible":true}, {"method":"quit"}.
// Closing stdin or the target window ends the process after releasing capture.

#define NOMINMAX
#include <windows.h>
#include <d3d11_4.h>
#include <dxgi1_2.h>
#include <d3dcompiler.h>
#include <wincodec.h>
#include <wrl/client.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Graphics.Capture.h>
#include <winrt/Windows.Graphics.DirectX.Direct3D11.h>
#include <winrt/Windows.Foundation.Metadata.h>
#include <windows.graphics.capture.interop.h>
#include <windows.graphics.directx.direct3d11.interop.h>

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <fcntl.h>
#include <io.h>
#include <iostream>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

using Microsoft::WRL::ComPtr;
namespace capture = winrt::Windows::Graphics::Capture;
namespace dx = winrt::Windows::Graphics::DirectX;
using winrt::Windows::Graphics::SizeInt32;

static std::mutex g_out;
static std::atomic<bool> g_running{true};
static std::atomic<bool> g_visible{true};
static std::atomic<int> g_maxEdge{360};

static void write_message(uint8_t type, const void* payload, uint32_t size) {
    std::lock_guard<std::mutex> lock(g_out);
    uint8_t header[5];
    header[0] = type;
    std::memcpy(header + 1, &size, 4);
    std::fwrite(header, 1, 5, stdout);
    if (size > 0) std::fwrite(payload, 1, size, stdout);
    std::fflush(stdout);
}

static std::string json_escape(const std::string& input) {
    std::string out;
    out.reserve(input.size() + 8);
    for (unsigned char c : input) {
        switch (c) {
        case '"': out += "\\\""; break;
        case '\\': out += "\\\\"; break;
        case '\n': out += "\\n"; break;
        case '\r': out += "\\r"; break;
        case '\t': out += "\\t"; break;
        default:
            if (c < 0x20) {
                char buffer[8];
                std::snprintf(buffer, sizeof(buffer), "\\u%04x", c);
                out += buffer;
            } else {
                out.push_back(static_cast<char>(c));
            }
        }
    }
    return out;
}

static void send_json(const std::string& json) {
    write_message(1, json.data(), static_cast<uint32_t>(json.size()));
}

static std::string wide_to_utf8(const std::wstring& value) {
    if (value.empty()) return {};
    int size = WideCharToMultiByte(CP_UTF8, 0, value.data(), static_cast<int>(value.size()), nullptr, 0, nullptr, nullptr);
    if (size <= 0) return {};
    std::string out(static_cast<size_t>(size), '\0');
    WideCharToMultiByte(CP_UTF8, 0, value.data(), static_cast<int>(value.size()), out.data(), size, nullptr, nullptr);
    return out;
}

static std::string window_title(HWND hwnd) {
    int length = GetWindowTextLengthW(hwnd);
    if (length <= 0) return {};
    std::wstring buffer(static_cast<size_t>(length + 1), L'\0');
    int copied = GetWindowTextW(hwnd, buffer.data(), length + 1);
    buffer.resize(static_cast<size_t>(std::max(0, copied)));
    return wide_to_utf8(buffer);
}

static int find_int_field(const std::string& line, const char* name, int fallback) {
    std::string key = std::string("\"") + name + "\"";
    auto pos = line.find(key);
    if (pos == std::string::npos) return fallback;
    pos = line.find(':', pos + key.size());
    if (pos == std::string::npos) return fallback;
    ++pos;
    while (pos < line.size() && (line[pos] == ' ' || line[pos] == '\t')) ++pos;
    char* end = nullptr;
    long value = std::strtol(line.c_str() + pos, &end, 10);
    return end == line.c_str() + pos ? fallback : static_cast<int>(value);
}

static bool find_bool_field(const std::string& line, const char* name, bool fallback) {
    std::string key = std::string("\"") + name + "\"";
    auto pos = line.find(key);
    if (pos == std::string::npos) return fallback;
    pos = line.find(':', pos + key.size());
    if (pos == std::string::npos) return fallback;
    ++pos;
    while (pos < line.size() && (line[pos] == ' ' || line[pos] == '\t')) ++pos;
    if (line.compare(pos, 4, "true") == 0) return true;
    if (line.compare(pos, 5, "false") == 0) return false;
    return fallback;
}

static bool find_method(const std::string& line, const char* method) {
    return line.find(std::string("\"method\":\"") + method + "\"") != std::string::npos ||
           line.find(std::string("\"method\": \"") + method + "\"") != std::string::npos;
}

static void read_commands() {
    std::string line;
    while (std::getline(std::cin, line)) {
        if (find_method(line, "quit")) {
            g_running = false;
            break;
        }
        if (find_method(line, "resize")) {
            int edge = find_int_field(line, "maxEdge", 0);
            if (edge >= 120 && edge <= 1440) g_maxEdge = edge;
        } else if (find_method(line, "visible")) {
            g_visible = find_bool_field(line, "visible", true);
        }
    }
    g_running = false;
}

static HWND resolve_hwnd(HWND hwnd) {
    if (!hwnd || !IsWindow(hwnd)) return nullptr;
    HWND root = GetAncestor(hwnd, GA_ROOT);
    return root && IsWindow(root) ? root : hwnd;
}

static SizeInt32 clamp_size(SizeInt32 size) {
    size.Width = std::max(1, std::min(size.Width, 8192));
    size.Height = std::max(1, std::min(size.Height, 8192));
    return size;
}

static capture::GraphicsCaptureItem create_item(HWND hwnd) {
    auto factory = winrt::get_activation_factory<capture::GraphicsCaptureItem, IGraphicsCaptureItemInterop>();
    capture::GraphicsCaptureItem item{nullptr};
    winrt::check_hresult(factory->CreateForWindow(
        hwnd, winrt::guid_of<capture::GraphicsCaptureItem>(), winrt::put_abi(item)));
    return item;
}

static std::vector<uint8_t> encode_jpeg(IWICImagingFactory* factory, const uint8_t* bgra, UINT width, UINT height, UINT pitch) {
    // WIC JPEG writes 24bpp BGR; strip alpha while keeping B,G,R order.
    const size_t row = static_cast<size_t>(width) * 3u;
    std::vector<uint8_t> bgr(row * static_cast<size_t>(height));
    for (UINT y = 0; y < height; ++y) {
        const uint8_t* src = bgra + static_cast<size_t>(y) * pitch;
        uint8_t* dst = bgr.data() + static_cast<size_t>(y) * row;
        for (UINT x = 0; x < width; ++x) {
            dst[x * 3 + 0] = src[x * 4 + 0];
            dst[x * 3 + 1] = src[x * 4 + 1];
            dst[x * 3 + 2] = src[x * 4 + 2];
        }
    }
    ComPtr<IWICBitmap> bitmap;
    if (FAILED(factory->CreateBitmapFromMemory(width, height, GUID_WICPixelFormat24bppBGR, static_cast<UINT>(row),
            static_cast<UINT>(bgr.size()), bgr.data(), &bitmap))) {
        return {};
    }
    ComPtr<IStream> stream;
    if (FAILED(CreateStreamOnHGlobal(nullptr, TRUE, &stream))) return {};
    ComPtr<IWICBitmapEncoder> encoder;
    if (FAILED(factory->CreateEncoder(GUID_ContainerFormatJpeg, nullptr, &encoder))) return {};
    if (FAILED(encoder->Initialize(stream.Get(), WICBitmapEncoderNoCache))) return {};
    ComPtr<IWICBitmapFrameEncode> frame;
    if (FAILED(encoder->CreateNewFrame(&frame, nullptr))) return {};
    if (FAILED(frame->Initialize(nullptr))) return {};
    if (FAILED(frame->SetSize(width, height))) return {};
    WICPixelFormatGUID format = GUID_WICPixelFormat24bppBGR;
    if (FAILED(frame->SetPixelFormat(&format))) return {};
    if (FAILED(frame->WriteSource(bitmap.Get(), nullptr))) return {};
    if (FAILED(frame->Commit())) return {};
    if (FAILED(encoder->Commit())) return {};
    STATSTG stat{};
    if (FAILED(stream->Stat(&stat, STATFLAG_NONAME))) return {};
    HGLOBAL global = nullptr;
    if (FAILED(GetHGlobalFromStream(stream.Get(), &global)) || !global) return {};
    SIZE_T size = static_cast<SIZE_T>(stat.cbSize.QuadPart);
    void* data = GlobalLock(global);
    if (!data) return {};
    std::vector<uint8_t> out(static_cast<const uint8_t*>(data), static_cast<const uint8_t*>(data) + size);
    GlobalUnlock(global);
    return out;
}

static ComPtr<ID3DBlob> compile_shader(const char* source, const char* entry, const char* target) {
    ComPtr<ID3DBlob> blob;
    ComPtr<ID3DBlob> errors;
    HRESULT hr = D3DCompile(source, std::strlen(source), nullptr, nullptr, nullptr, entry, target,
        D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &blob, &errors);
    if (FAILED(hr)) {
        if (errors) send_json(std::string("{\"event\":\"error\",\"message\":\"shader compile failed\"}"));
        return nullptr;
    }
    return blob;
}

int main(int argc, char** argv) {
    winrt::init_apartment(winrt::apartment_type::multi_threaded);
    _setmode(_fileno(stdout), _O_BINARY);
    if (argc < 2) {
        send_json("{\"event\":\"error\",\"message\":\"missing window handle\"}");
        return 2;
    }
    HWND hwnd = resolve_hwnd(reinterpret_cast<HWND>(static_cast<uintptr_t>(std::strtoull(argv[1], nullptr, 10))));
    int fps = argc >= 3 ? std::max(1, std::min(15, std::atoi(argv[2]))) : 15;
    if (argc >= 4) {
        int edge = std::atoi(argv[3]);
        if (edge >= 120 && edge <= 1440) g_maxEdge = edge;
    }
    if (!hwnd || !IsWindow(hwnd)) {
        send_json("{\"event\":\"error\",\"code\":\"window-not-found\",\"message\":\"The selected window is unavailable.\"}");
        return 3;
    }
    DWORD owner_pid = 0;
    GetWindowThreadProcessId(hwnd, &owner_pid);

    std::thread input_thread(read_commands);
    input_thread.detach();

    HRESULT co = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    ComPtr<IWICImagingFactory> wic;
    if (FAILED(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic)))) {
        send_json("{\"event\":\"error\",\"message\":\"Windows Imaging Component is unavailable.\"}");
        return 4;
    }
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> context;
    D3D_FEATURE_LEVEL level{};
    const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0};
    if (FAILED(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            levels, 2, D3D11_SDK_VERSION, &device, &level, &context))) {
        send_json("{\"event\":\"error\",\"message\":\"Direct3D 11 is unavailable for window capture.\"}");
        return 5;
    }
    if (!capture::GraphicsCaptureSession::IsSupported()) {
        send_json("{\"event\":\"error\",\"message\":\"Windows Graphics Capture is unavailable on this system.\"}");
        return 6;
    }
    ComPtr<ID3D11Multithread> multithread;
    if (SUCCEEDED(device.As(&multithread))) multithread->SetMultithreadProtected(TRUE);

    ComPtr<IDXGIDevice> dxgi_device;
    ComPtr<IInspectable> inspectable;
    dx::Direct3D11::IDirect3DDevice winrt_device{nullptr};
    if (FAILED(device.As(&dxgi_device)) ||
        FAILED(CreateDirect3D11DeviceFromDXGIDevice(dxgi_device.Get(), &inspectable)) ||
        FAILED(inspectable->QueryInterface(winrt::guid_of<dx::Direct3D11::IDirect3DDevice>(), winrt::put_abi(winrt_device)))) {
        send_json("{\"event\":\"error\",\"message\":\"Could not create the WinRT Direct3D device.\"}");
        return 7;
    }

    capture::GraphicsCaptureItem item{nullptr};
    capture::Direct3D11CaptureFramePool pool(nullptr);
    capture::GraphicsCaptureSession session(nullptr);
    capture::GraphicsCaptureItem::Closed_revoker revoked;
    auto live_epoch = std::make_shared<std::atomic<uint64_t>>(0);
    auto closed_epoch = std::make_shared<std::atomic<uint64_t>>(0);
    SizeInt32 source{1, 1};

    auto close_capture = [&]() {
        live_epoch->fetch_add(1, std::memory_order_acq_rel);
        revoked = {};
        try { if (session) session.Close(); } catch (...) {}
        try { if (pool) pool.Close(); } catch (...) {}
        session = nullptr;
        pool = nullptr;
        item = nullptr;
    };

    auto capture_closed = [&]() {
        if (!session || !pool) return true;
        uint64_t live = live_epoch->load(std::memory_order_acquire);
        return closed_epoch->load(std::memory_order_acquire) == live;
    };

    auto open_capture = [&]() -> bool {
        close_capture();
        HWND live = resolve_hwnd(hwnd);
        if (!live || !IsWindow(live) || IsIconic(live)) return false;
        hwnd = live;
        GetWindowThreadProcessId(hwnd, &owner_pid);
        try {
            item = create_item(hwnd);
        } catch (const winrt::hresult_error&) {
            return false;
        }
        auto raw = item.Size();
        if (raw.Width <= 0 || raw.Height <= 0) return false;
        source = clamp_size(raw);
        const uint64_t my = live_epoch->load(std::memory_order_acquire);
        try {
            pool = capture::Direct3D11CaptureFramePool::CreateFreeThreaded(
                winrt_device, dx::DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, source);
            session = pool.CreateCaptureSession(item);
            if (auto s2 = session.try_as<capture::IGraphicsCaptureSession2>()) s2.IsCursorCaptureEnabled(false);
            if (auto s6 = session.try_as<capture::IGraphicsCaptureSession6>()) s6.IncludeSecondaryWindows(true);
            revoked = item.Closed(winrt::auto_revoke, [closed_epoch, my](auto&&, auto&&) {
                closed_epoch->store(my, std::memory_order_release);
            });
            session.StartCapture();
        } catch (const winrt::hresult_error&) {
            close_capture();
            return false;
        }
        return true;
    };

    if (!open_capture()) {
        send_json("{\"event\":\"error\",\"code\":\"capture-failed\",\"message\":\"Could not start window capture.\"}");
        return 10;
    }

    const char* shader = R"(
        struct S { float4 p: SV_POSITION; float2 uv: TEXCOORD0; };
        S vs(uint id: SV_VertexID) { S s; s.uv = float2((id << 1) & 2, id & 2); s.p = float4(s.uv * float2(2,-2) + float2(-1,1), 0, 1); return s; }
        Texture2D t: register(t0); SamplerState sm: register(s0);
        float4 ps(S s): SV_TARGET { return float4(t.Sample(sm, s.uv).rgb, 1); }
    )";
    ComPtr<ID3DBlob> vs_blob = compile_shader(shader, "vs", "vs_4_0");
    ComPtr<ID3DBlob> ps_blob = compile_shader(shader, "ps", "ps_4_0");
    if (!vs_blob || !ps_blob) return 11;
    ComPtr<ID3D11VertexShader> vertex_shader;
    ComPtr<ID3D11PixelShader> pixel_shader;
    device->CreateVertexShader(vs_blob->GetBufferPointer(), vs_blob->GetBufferSize(), nullptr, &vertex_shader);
    device->CreatePixelShader(ps_blob->GetBufferPointer(), ps_blob->GetBufferSize(), nullptr, &pixel_shader);
    D3D11_SAMPLER_DESC sampler_desc{};
    sampler_desc.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
    sampler_desc.AddressU = sampler_desc.AddressV = sampler_desc.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    sampler_desc.MaxLOD = D3D11_FLOAT32_MAX;
    sampler_desc.ComparisonFunc = D3D11_COMPARISON_NEVER;
    ComPtr<ID3D11SamplerState> sampler;
    device->CreateSamplerState(&sampler_desc, &sampler);

    ComPtr<ID3D11Texture2D> fallback_source;
    ComPtr<ID3D11ShaderResourceView> fallback_view;
    ComPtr<ID3D11Texture2D> scaled_texture;
    ComPtr<ID3D11RenderTargetView> scaled_view;
    ComPtr<ID3D11Texture2D> staging;
    UINT scaled_width = 0, scaled_height = 0;

    auto recreate_targets = [&](UINT width, UINT height) {
        if (scaled_width == width && scaled_height == height && scaled_texture) return true;
        scaled_view.Reset();
        scaled_texture.Reset();
        staging.Reset();
        D3D11_TEXTURE2D_DESC desc{};
        desc.Width = width;
        desc.Height = height;
        desc.MipLevels = desc.ArraySize = 1;
        desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        desc.SampleDesc.Count = 1;
        desc.Usage = D3D11_USAGE_DEFAULT;
        desc.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
        if (FAILED(device->CreateTexture2D(&desc, nullptr, &scaled_texture))) return false;
        if (FAILED(device->CreateRenderTargetView(scaled_texture.Get(), nullptr, &scaled_view))) return false;
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        if (FAILED(device->CreateTexture2D(&desc, nullptr, &staging))) return false;
        scaled_width = width;
        scaled_height = height;
        return true;
    };

    std::string title = window_title(hwnd);
    send_json("{\"event\":\"ready\",\"title\":\"" + json_escape(title) + "\",\"width\":" +
        std::to_string(source.Width) + ",\"height\":" + std::to_string(source.Height) + "}");

    using Clock = std::chrono::steady_clock;
    auto interval = std::chrono::duration_cast<Clock::duration>(std::chrono::duration<double>(1.0 / fps));
    auto next_frame = Clock::now();
    auto next_check = Clock::now();
    UINT64 last_identity = 0;
    DWORD last_pid = owner_pid;
    bool advised = false;
    int reopen_failures = 0;
    int jpeg_count = 0;
    int no_frame_rounds = 0;
    auto session_started = Clock::now();

    auto announce_ready = [&]() {
        title = window_title(hwnd);
        send_json("{\"event\":\"ready\",\"title\":\"" + json_escape(title) + "\",\"width\":" +
            std::to_string(source.Width) + ",\"height\":" + std::to_string(source.Height) + "}");
    };

    auto mark_session_closed = [&]() {
        closed_epoch->store(live_epoch->load(std::memory_order_acquire), std::memory_order_release);
    };

    while (g_running) {
        auto now = Clock::now();
        if (now >= next_check) {
            HWND live = resolve_hwnd(hwnd);
            DWORD pid = 0;
            if (live) GetWindowThreadProcessId(live, &pid);
            if (!live || !IsWindow(live) || (pid != 0 && owner_pid != 0 && pid != owner_pid)) {
                break;
            }
            hwnd = live;
            next_check = now + std::chrono::milliseconds(250);
        }
        if (IsIconic(hwnd)) {
            session_started = now;
            std::this_thread::sleep_for(std::chrono::milliseconds(200));
            continue;
        }
        if (capture_closed()) {
            fallback_source.Reset();
            fallback_view.Reset();
            scaled_width = scaled_height = 0;
            if (!open_capture()) {
                if (++reopen_failures >= 8) {
                    send_json("{\"event\":\"error\",\"code\":\"capture-failed\",\"message\":\"Could not start window capture.\"}");
                    break;
                }
                std::this_thread::sleep_for(std::chrono::milliseconds(200));
                continue;
            }
            reopen_failures = 0;
            session_started = Clock::now();
            announce_ready();
        }
        if (!g_visible.load()) {
            session_started = now;
            std::this_thread::sleep_for(std::chrono::milliseconds(30));
            continue;
        }
        if (jpeg_count == 0 && now - session_started > std::chrono::seconds(4)) {
            if (++no_frame_rounds >= 2) {
                send_json("{\"event\":\"error\",\"code\":\"capture-failed\",\"message\":\"Window capture produced no frames.\"}");
                break;
            }
            mark_session_closed();
            session_started = now;
            continue;
        }
        capture::Direct3D11CaptureFrame frame{nullptr};
        try {
            frame = pool.TryGetNextFrame();
        } catch (const winrt::hresult_error&) {
            mark_session_closed();
            continue;
        }
        if (!frame) {
            std::this_thread::sleep_for(std::chrono::milliseconds(6));
            continue;
        }
        auto frame_size = clamp_size(frame.ContentSize());
        if (frame.ContentSize().Width < 1 || frame.ContentSize().Height < 1) continue;
        if (frame_size.Width != source.Width || frame_size.Height != source.Height) {
            source = frame_size;
            try {
                pool.Recreate(winrt_device, dx::DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, source);
            } catch (const winrt::hresult_error&) {
                mark_session_closed();
                continue;
            }
            fallback_source.Reset();
            fallback_view.Reset();
        }
        auto now2 = Clock::now();
        if (now2 < next_frame) continue;
        next_frame = std::chrono::time_point_cast<Clock::duration>(
            Clock::time_point(interval * (now2.time_since_epoch() / interval + 1)));

        ComPtr<ID3D11Texture2D> input;
        try {
            auto access = frame.Surface().as<Windows::Graphics::DirectX::Direct3D11::IDirect3DDxgiInterfaceAccess>();
            if (FAILED(access->GetInterface(IID_PPV_ARGS(&input)))) continue;
        } catch (const winrt::hresult_error&) {
            mark_session_closed();
            continue;
        }
        ComPtr<ID3D11ShaderResourceView> frame_view;
        ID3D11ShaderResourceView* resource = nullptr;
        if (SUCCEEDED(device->CreateShaderResourceView(input.Get(), nullptr, &frame_view))) {
            resource = frame_view.Get();
        } else {
            if (!fallback_source) {
                D3D11_TEXTURE2D_DESC desc{};
                desc.Width = source.Width;
                desc.Height = source.Height;
                desc.MipLevels = desc.ArraySize = 1;
                desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
                desc.SampleDesc.Count = 1;
                desc.BindFlags = D3D11_BIND_SHADER_RESOURCE;
                if (FAILED(device->CreateTexture2D(&desc, nullptr, &fallback_source))) continue;
                if (FAILED(device->CreateShaderResourceView(fallback_source.Get(), nullptr, &fallback_view))) continue;
            }
            D3D11_BOX box{0, 0, 0, static_cast<UINT>(source.Width), static_cast<UINT>(source.Height), 1};
            context->CopySubresourceRegion(fallback_source.Get(), 0, 0, 0, 0, input.Get(), 0, &box);
            resource = fallback_view.Get();
        }
        int max_edge = std::max(120, std::min(1440, g_maxEdge.load()));
        double scale = std::min(1.0, static_cast<double>(max_edge) / std::max(source.Width, source.Height));
        UINT out_w = std::max(1u, static_cast<UINT>(source.Width * scale));
        UINT out_h = std::max(1u, static_cast<UINT>(source.Height * scale));
        if (!recreate_targets(out_w, out_h)) continue;
        D3D11_VIEWPORT viewport{0, 0, static_cast<float>(out_w), static_cast<float>(out_h), 0, 1};
        context->RSSetViewports(1, &viewport);
        ID3D11RenderTargetView* target = scaled_view.Get();
        context->OMSetRenderTargets(1, &target, nullptr);
        context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        context->VSSetShader(vertex_shader.Get(), nullptr, 0);
        context->PSSetShader(pixel_shader.Get(), nullptr, 0);
        context->PSSetShaderResources(0, 1, &resource);
        context->PSSetSamplers(0, 1, &sampler);
        context->Draw(3, 0);
        resource = nullptr;
        context->PSSetShaderResources(0, 1, &resource);
        context->OMSetRenderTargets(0, nullptr, nullptr);
        context->CopyResource(staging.Get(), scaled_texture.Get());
        D3D11_MAPPED_SUBRESOURCE mapped{};
        if (FAILED(context->Map(staging.Get(), 0, D3D11_MAP_READ, 0, &mapped))) continue;
        auto jpeg = encode_jpeg(wic.Get(), static_cast<const uint8_t*>(mapped.pData), out_w, out_h, mapped.RowPitch);
        context->Unmap(staging.Get(), 0);
        if (jpeg.empty()) continue;
        size_t payload = 8 + jpeg.size();
        if (payload > 4u * 1024u * 1024u) continue;
        std::vector<uint8_t> message(payload);
        message[0] = static_cast<uint8_t>(out_w & 0xFF);
        message[1] = static_cast<uint8_t>((out_w >> 8) & 0xFF);
        message[2] = static_cast<uint8_t>((out_w >> 16) & 0xFF);
        message[3] = static_cast<uint8_t>((out_w >> 24) & 0xFF);
        message[4] = static_cast<uint8_t>(out_h & 0xFF);
        message[5] = static_cast<uint8_t>((out_h >> 8) & 0xFF);
        message[6] = static_cast<uint8_t>((out_h >> 16) & 0xFF);
        message[7] = static_cast<uint8_t>((out_h >> 24) & 0xFF);
        std::memcpy(message.data() + 8, jpeg.data(), jpeg.size());
        write_message(2, message.data(), static_cast<uint32_t>(message.size()));
        jpeg_count += 1;
        reopen_failures = 0;
        no_frame_rounds = 0;
        (void)last_identity;
        (void)last_pid;
        (void)advised;
    }

    g_running = false;
    close_capture();
    if (SUCCEEDED(co)) CoUninitialize();
    return 0;
}
