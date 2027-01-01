import SwiftUI
import AVKit
import AVFoundation
import UIKit

private enum VideoPanel: Equatable {
    case none, captions, speed, more
}

private enum PlayerDragKind {
    case undecided, seek, volume, brightness, pan
}

private enum PlayerGestureHud: Equatable {
    case seek(current: Double, duration: Double, delta: Double)
    case volume(Float)
    case brightness(CGFloat)
}

private struct DrawerScrollTopKey: PreferenceKey {
    static var defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = nextValue() }
}

private struct ActivityShareSheet: UIViewControllerRepresentable {
    let items: [Any]
    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }
    func updateUIViewController(_ uiViewController: UIActivityViewController, context: Context) {}
}

struct PlayerLayerView: UIViewRepresentable {
    let player: AVPlayer
    var gravity: AVLayerVideoGravity = .resizeAspect
    var mirrored: Bool = false

    func makeUIView(context: Context) -> PlayerUIView {
        let view = PlayerUIView()
        view.playerLayer.player = player
        view.apply(gravity: gravity, mirrored: mirrored)
        view.backgroundColor = .black
        return view
    }

    func updateUIView(_ view: PlayerUIView, context: Context) {
        view.playerLayer.player = player
        view.apply(gravity: gravity, mirrored: mirrored)
    }
}

final class PlayerUIView: UIView {
    override class var layerClass: AnyClass { AVPlayerLayer.self }
    var playerLayer: AVPlayerLayer { layer as! AVPlayerLayer }
    override func layoutSubviews() {
        super.layoutSubviews()
        playerLayer.frame = bounds
    }

    func apply(gravity: AVLayerVideoGravity, mirrored: Bool) {
        playerLayer.videoGravity = gravity
        playerLayer.setAffineTransform(mirrored ? CGAffineTransform(scaleX: -1, y: 1) : .identity)
    }
}

struct MediaPlayerView: View {
    let info: MediaStreamInfo?
    let fallbackKind: String
    var name: String = ""
    var shareURL: URL? = nil
    var sourcePath: String? = nil
    var repository: PreviewRepository? = nil
    var onBack: () -> Void = {}

    @State private var player: AVPlayer? = nil
    @State private var playing = false
    @State private var ended = false
    @State private var ready = false
    @State private var current: Double = 0
    @State private var duration: Double = 0
    @State private var scrubbing = false
    @State private var showControls = true
    @State private var locked = false
    @State private var showUnlock = false
    @State private var fullscreen = false
    @State private var restoreLandscape = false
    @State private var speed: Float = 1
    @State private var volume: Float = 1
    @State private var speedOpen = false
    @State private var panel: VideoPanel = .none
    @State private var lastCaptionTrack = "off"
    @State private var shareSheetOpen = false
    @State private var drawerAtTop = true
    @AppStorage("xgrass.player.mirror") private var mirror = false
    @AppStorage("xgrass.player.loop") private var loop = false
    @AppStorage("xgrass.player.autoplay") private var autoplay = false
    @AppStorage("xgrass.player.ratio") private var ratio = "auto"
    @AppStorage("xgrass.player.hideBars") private var hideBars = false
    @AppStorage("xgrass.player.lightsOff") private var lightsOff = false
    @AppStorage("xgrass.player.captionLarge") private var captionLarge = false
    @State private var hud: String? = nil
    @State private var gestureHud: PlayerGestureHud? = nil
    @State private var dragKind: PlayerDragKind = .undecided
    @State private var seekAnchor = 0.0
    @State private var volumeAnchor: Float = 1
    @State private var brightnessAnchor: CGFloat = 1
    @State private var videoZoom: CGFloat = 1
    @State private var videoPan: CGSize = .zero
    @State private var pinchBase: CGFloat = 1
    @State private var panAnchor: CGSize = .zero
    @State private var pinching = false
    @State private var lastLiveSeek = -1.0
    @State private var lastLiveSeekAt: CFTimeInterval = 0
    @State private var savedBrightness: CGFloat?
    @State private var timeObserver: Any? = nil
    @State private var endObserver: NSObjectProtocol? = nil
    @State private var statusObserver: NSKeyValueObservation? = nil
    @State private var mediaProxy: NodeMediaProxy? = nil
    @State private var errorText: String? = nil
    @State private var coverExpanded = true
    @State private var tracks: [CueTrack] = []
    @State private var trackId: String = "off"
    @State private var cues: [MediaCue] = []
    @State private var danmakuOn = false
    @State private var danmakuItems: [DanmakuItem] = []
    @State private var tracksReady = false
    @State private var danmakuSearchOpen = false
    @State private var danmakuQuery = ""
    @State private var danmakuResults: [DanmakuHit] = []
    @State private var danmakuSuggestedId: String? = nil
    @State private var danmakuStatus: DanmakuBoxStatus = .idle
    @State private var danmakuSyncingId: String? = nil
    @State private var autoSearchedPath: String? = nil
    @State private var searchGeneration = 0
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var isAudio: Bool { fallbackKind == "audio" }
    private var en: Bool { locale == "en" }
    private let rates: [Float] = [0.5, 0.75, 1, 1.25, 1.5, 2]
    private var lyrics: LyricsWindow { MediaCues.lyricsWindow(cues, time: current) }
    private var staticLyrics: Bool { MediaCues.isStaticLyrics(cues) }
    private var captionTracks: [CueTrack] { MediaCues.captionTracks(tracks) }
    private var danmakuTracks: [CueTrack] { MediaCues.danmakuTracks(tracks) }

    var body: some View {
        GeometryReader { geo in
            let landscape = geo.size.width > geo.size.height
            let insets = geo.safeAreaInsets
            let portraitDrawer = !isAudio && !landscape && panel == .more
            let drawerMin: CGFloat = 200
            let stageHeight = portraitDrawer
                ? min(geo.size.width * 9 / 16, max(120, geo.size.height - drawerMin))
                : geo.size.height
            let sidePanelHidden = !isAudio && landscape && panel != .none
            let panelForcesChrome = !isAudio && !landscape && panel == .more
            let chromeVisible = isAudio || (!locked && !sidePanelHidden && (showControls || !playing || panelForcesChrome))
            ZStack(alignment: .topLeading) {
                if portraitDrawer {
                    c.bgSoft.ignoresSafeArea(edges: .bottom)
                } else if lightsOff && !isAudio {
                    Color.black.ignoresSafeArea()
                } else {
                    c.bg.ignoresSafeArea()
                }
                if let player, !isAudio {
                    videoStage(
                        player: player,
                        size: CGSize(width: geo.size.width, height: stageHeight),
                        landscape: landscape,
                        chromeVisible: chromeVisible,
                        safeLeading: insets.leading,
                        safeTrailing: insets.trailing,
                        safeBottom: insets.bottom
                    )
                    .frame(width: geo.size.width, height: stageHeight)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                } else {
                    audioStage(size: geo.size, safeBottom: insets.bottom)
                }
                if !isAudio {
                    playerPanels(
                        landscape: landscape,
                        size: geo.size,
                        stageHeight: stageHeight,
                        safeTop: insets.top,
                        safeBottom: insets.bottom,
                        safeTrailing: insets.trailing
                    )
                }
            }
            .sheet(isPresented: $shareSheetOpen, onDismiss: {
                if panel == .more { closePanelAnimated() }
            }) {
                if let shareURL {
                    ActivityShareSheet(items: [shareURL])
                        .ignoresSafeArea()
                }
            }
            .statusBarHidden(fullscreen && !isAudio)
            .persistentSystemOverlays(fullscreen && !isAudio ? .hidden : .automatic)
            .onChange(of: geo.size) { old, new in
                let was = old.width > old.height
                let now = new.width > new.height
                if was && !now && (panel == .captions || panel == .speed) {
                    panel = .none
                }
            }
        }
        .ignoresSafeArea(edges: fullscreen && !isAudio ? .all : [])
        .task { await setup() }
        .onDisappear { teardown() }
        .onChange(of: fullscreen) { _, on in
            applyInterfaceOrientation(landscape: on && !isAudio ? true : restoreLandscape && !isAudio)
        }
        .task(id: "\(showControls)-\(playing)-\(locked)-\(isAudio)-\(danmakuSearchOpen)-\(speedOpen)-\(panel)-\(gestureHud != nil)") {
            guard showControls, playing, !isAudio, !locked, !danmakuSearchOpen, !speedOpen, panel == .none, gestureHud == nil else { return }
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            if playing && !locked && !danmakuSearchOpen && !speedOpen && panel == .none, gestureHud == nil { showControls = false }
        }
        .task(id: "\(showUnlock)-\(locked)") {
            guard locked, showUnlock else { return }
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            if locked { showUnlock = false }
        }
        .task(id: hud ?? "") {
            guard let hud, hud != "2.0x" else { return }
            try? await Task.sleep(nanoseconds: 700_000_000)
            self.hud = nil
        }
        .task(id: sourcePath ?? "") {
            searchGeneration += 1
            autoSearchedPath = nil
            danmakuSearchOpen = false
            danmakuQuery = ""
            danmakuResults = []
            danmakuSuggestedId = nil
            danmakuStatus = .idle
            danmakuSyncingId = nil
            panel = .none
            lastCaptionTrack = "off"
            resetVideoTransform()
            guard let sourcePath, let repository else {
                tracks = []
                trackId = "off"
                cues = []
                danmakuOn = false
                danmakuItems = []
                tracksReady = false
                return
            }
            let list = await repository.listCueTracks(path: sourcePath)
            tracks = list
            trackId = MediaCues.defaultCueTrack(list)?.id ?? "off"
            lastCaptionTrack = trackId
            danmakuOn = MediaCues.defaultDanmakuTrack(list) != nil
            tracksReady = true
        }
        .task(id: "auto-dm-\(sourcePath ?? "")-\(tracksReady)-\(danmakuTracks.isEmpty)-\(isAudio)") {
            guard !isAudio, let sourcePath, let repository, tracksReady, danmakuTracks.isEmpty else { return }
            guard autoSearchedPath != sourcePath else { return }
            autoSearchedPath = sourcePath
            await runDanmakuSearch("", auto: true)
        }
        .sheet(isPresented: $danmakuSearchOpen) {
            DanmakuSearchSheet(
                query: $danmakuQuery,
                results: danmakuResults,
                suggestedId: danmakuSuggestedId,
                status: danmakuStatus,
                syncingId: danmakuSyncingId,
                onSearch: { Task { await runDanmakuSearch(danmakuQuery, auto: false) } },
                onSelect: { hit in Task { await pickDanmaku(hit) } },
                onClose: { danmakuSearchOpen = false }
            )
        }
        .task(id: "\(sourcePath ?? "")|\(trackId)") {
            guard let sourcePath, let repository, trackId != "off" else {
                cues = []
                return
            }
            cues = (try? MediaCues.parseCueSource(await repository.fetchCueFile(path: sourcePath, id: trackId), hint: trackId)) ?? []
        }
        .task(id: "\(sourcePath ?? "")|\(danmakuOn)") {
            let id = MediaCues.defaultDanmakuTrack(danmakuTracks)?.id
            guard let sourcePath, let repository, danmakuOn, let id else {
                danmakuItems = []
                return
            }
            danmakuItems = (try? MediaDanmaku.parseDanmakuSource(await repository.fetchCueFile(path: sourcePath, id: id), hint: id)) ?? []
        }
    }

    @ViewBuilder
    private func videoLayer(player: AVPlayer) -> some View {
        let layer = PlayerLayerView(
            player: player,
            gravity: hideBars ? .resizeAspectFill : .resizeAspect,
            mirrored: mirror
        )
        if ratio == "4:3" {
            layer.aspectRatio(4 / 3, contentMode: .fit)
        } else if ratio == "16:9" {
            layer.aspectRatio(16 / 9, contentMode: .fit)
        } else {
            layer
        }
    }

    private func subtitleBottomInset(landscape: Bool, chromeVisible: Bool, safeBottom: CGFloat) -> CGFloat {
        guard chromeVisible, !locked else { return 28 }
        if landscape { return 96 + max(8, safeBottom) }
        return 52
    }

    private func videoStage(
        player: AVPlayer,
        size: CGSize,
        landscape: Bool,
        chromeVisible: Bool,
        safeLeading: CGFloat,
        safeTrailing: CGFloat,
        safeBottom: CGFloat
    ) -> some View {
        ZStack {
            videoLayer(player: player)
                .scaleEffect(videoZoom)
                .offset(videoPan)
                .animation(nil, value: videoZoom)
                .animation(nil, value: videoPan)
            DanmakuOverlay(
                items: danmakuItems,
                time: current,
                playing: playing,
                enabled: danmakuOn,
                reduceMotion: reduceMotion
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            if !lyrics.current.isEmpty {
                Text(lyrics.current)
                    .font(.system(size: (captionLarge ? 20 : 15) * scale, weight: .semibold))
                    .foregroundStyle(c.text)
                    .multilineTextAlignment(.center)
                    .lineLimit(2)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(c.bg.opacity(0.55), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .padding(.horizontal, 16)
                    .padding(.bottom, subtitleBottomInset(landscape: landscape, chromeVisible: chromeVisible, safeBottom: safeBottom))
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                    .allowsHitTesting(false)
            }
            if panel == .none {
                Color.clear
                    .contentShape(Rectangle())
                    .gesture(videoGestures(size: size))
                    .simultaneousGesture(videoPinchGesture(size: size))
            } else {
                Color.clear
                    .contentShape(Rectangle())
                    .onTapGesture {
                        if !locked { closePanelAnimated() }
                    }
            }
            if player != nil && !ready && errorText == nil {
                ProgressView()
            }
            if let errorText {
                Text(errorText)
                    .font(.system(size: 13 * scale))
                    .foregroundStyle(c.red)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 16).padding(.vertical, 10)
                    .background(c.surface.opacity(0.92), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .padding(.horizontal, 24)
            }
            if let gestureHud {
                gestureHudCard(gestureHud)
            } else if let hud {
                Text(hud)
                    .font(.system(size: 14 * scale, weight: .semibold))
                    .foregroundStyle(c.text)
                    .padding(.horizontal, 14).padding(.vertical, 8)
                    .background(c.surface.opacity(0.88), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            }
            if chromeVisible {
                chrome(
                    landscape: landscape,
                    safeBottom: safeBottom,
                    safeLeading: safeLeading,
                    safeTrailing: safeTrailing
                )
            }
            if videoZoomed {
                resetVideoButton(landscape: landscape, chromeVisible: chromeVisible, safeBottom: safeBottom)
            }
            if landscape {
                lockChips(
                    landscape: fullscreen,
                    safeLeading: safeLeading,
                    safeTrailing: safeTrailing,
                    chromeVisible: chromeVisible
                )
            }
        }
        .frame(width: size.width, height: size.height)
        .clipped()
        .accessibilityHidden(landscape && panel != .none)
    }

    private var overlayOpen: Bool { speedOpen || panel != .none }

    private func setPanel(_ next: VideoPanel) {
        guard panel != next else { return }
        if reduceMotion {
            panel = next
        } else {
            withAnimation(.easeOut(duration: 0.18)) { panel = next }
        }
    }

    private func closePanelAnimated() {
        guard panel != .none else { return }
        setPanel(.none)
        showControls = true
    }

    private func closeOverlays() {
        speedOpen = false
        if panel != .none { panel = .none }
    }

    private func toggleLock() {
        if locked {
            locked = false
            showUnlock = false
            showControls = true
        } else {
            locked = true
            showUnlock = false
            showControls = false
            closeOverlays()
        }
    }

    private func sidePanelMetrics(kind: VideoPanel, size: CGSize, safeTrailing: CGFloat) -> (width: CGFloat, trailing: CGFloat, gradientStart: CGFloat) {
        let trailing: CGFloat
        let width: CGFloat
        switch kind {
        case .captions:
            width = min(280, max(208, size.width * 0.24))
            trailing = max(size.width * 0.04, safeTrailing + 8)
        case .more:
            width = min(400, max(296, size.width * 0.37))
            trailing = max(size.width * 0.09, safeTrailing + 8)
        case .speed:
            width = 128
            trailing = max(16, safeTrailing + 8)
        case .none:
            width = 0
            trailing = 0
        }
        let available = max(160, size.width - trailing - 16)
        let fitted = min(width, available)
        let left = size.width - trailing - fitted
        let gradientStart = max(0, min(0.9, (left - size.width * 0.16) / max(size.width, 1)))
        return (fitted, trailing, gradientStart)
    }

    @ViewBuilder
    private func playerPanels(
        landscape: Bool,
        size: CGSize,
        stageHeight: CGFloat,
        safeTop: CGFloat,
        safeBottom: CGFloat,
        safeTrailing: CGFloat
    ) -> some View {
        if landscape {
            if panel != .none {
                landscapePanel(kind: panel, size: size, safeTop: safeTop, safeBottom: safeBottom, safeTrailing: safeTrailing)
                    .transition(reduceMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
                    .zIndex(5)
            }
        } else if panel == .more {
            portraitDrawer(size: size, safeBottom: safeBottom)
                .frame(width: size.width, height: max(0, size.height - stageHeight))
                .transition(reduceMotion ? .opacity : .move(edge: .bottom))
                .frame(width: size.width, height: size.height, alignment: .bottom)
                .zIndex(5)
        }
    }

    private func landscapePanel(
        kind: VideoPanel,
        size: CGSize,
        safeTop: CGFloat,
        safeBottom: CGFloat,
        safeTrailing: CGFloat
    ) -> some View {
        let metrics = sidePanelMetrics(kind: kind, size: size, safeTrailing: safeTrailing)
        let contentHeight = max(0, size.height - safeTop - safeBottom)
        return ZStack(alignment: .topLeading) {
            LinearGradient(
                stops: [
                    .init(color: Color.black.opacity(0), location: metrics.gradientStart),
                    .init(color: Color.black.opacity(0.42), location: metrics.gradientStart + (1 - metrics.gradientStart) * 0.45),
                    .init(color: Color.black.opacity(0.84), location: 1),
                ],
                startPoint: .leading,
                endPoint: .trailing
            )
            .frame(width: size.width, height: size.height)
            .contentShape(Rectangle())
            .onTapGesture { closePanelAnimated() }
            HStack(spacing: 0) {
                Spacer(minLength: 0)
                Group {
                    switch kind {
                    case .captions:
                        captionsSideContent(width: metrics.width, availableHeight: contentHeight)
                    case .more:
                        moreSideContent(width: metrics.width, safeBottom: safeBottom)
                    case .speed:
                        speedSideContent(width: metrics.width)
                    case .none:
                        EmptyView()
                    }
                }
                .frame(width: metrics.width)
                .frame(maxHeight: .infinity, alignment: kind == .captions || kind == .speed ? .center : .top)
                .contentShape(Rectangle())
                .simultaneousGesture(TapGesture().onEnded {})
                .simultaneousGesture(sideSwipeGesture())
            }
            .padding(.top, safeTop)
            .padding(.bottom, safeBottom)
            .padding(.trailing, metrics.trailing)
            .frame(width: size.width, height: size.height, alignment: .topLeading)
        }
        .environment(\.colorScheme, .dark)
        .accessibilityAddTraits(.isModal)
        .accessibilityAction(.escape) { closePanelAnimated() }
    }

    private func sideSwipeGesture() -> some Gesture {
        DragGesture(minimumDistance: 24).onEnded { value in
            let dx = value.translation.width
            let dy = value.translation.height
            if dx > 60 && abs(dx) > abs(dy) {
                closePanelAnimated()
            }
        }
    }

    private func captionDisplayLabel(_ track: CueTrack) -> String {
        let duplicate = captionTracks.filter { $0.label == track.label }.count > 1
        guard duplicate else { return track.label }
        let lang = (track.lang ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if !lang.isEmpty { return "\(track.label) · \(lang)" }
        return "\(track.label) · \(track.kind == "sidecar" ? (en ? "Sidecar" : "侧车") : (en ? "Embedded" : "内嵌"))"
    }

    private func captionFullLabel(_ track: CueTrack) -> String {
        let lang = (track.lang ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let source = track.kind == "sidecar" ? (en ? "Sidecar" : "侧车") : (en ? "Embedded" : "内嵌")
        return [track.label, lang, source].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private func selectCaption(_ id: String) {
        trackId = id
        if id != "off" { lastCaptionTrack = id }
    }

    private func toggleCaptions() {
        guard !captionTracks.isEmpty else { return }
        if trackId == "off" {
            if let restored = captionTracks.first(where: { $0.id == lastCaptionTrack }) {
                selectCaption(restored.id)
            } else if let first = captionTracks.first {
                selectCaption(first.id)
            }
        } else {
            trackId = "off"
        }
    }

    private func captionsSideContent(width: CGFloat, availableHeight: CGFloat) -> some View {
        let rowCount = captionTracks.count + 1
        let titleHeight = 22 * max(1, scale)
        let reserved = titleHeight + 13 + 16 + 52 + 4
        let maxList = max(52, availableHeight - reserved)
        let listHeight = min(CGFloat(rowCount) * 52, maxList)
        return VStack(alignment: .leading, spacing: 0) {
            Text(en ? "Captions" : "字幕")
                .font(.system(size: 13 * scale))
                .foregroundStyle(Color.white.opacity(0.55))
                .frame(maxWidth: .infinity, alignment: .leading)
            Spacer().frame(height: 13)
            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 0) {
                    captionChoiceRow(label: en ? "Off" : "关闭", selected: trackId == "off", a11y: en ? "Off" : "关闭") {
                        selectCaption("off")
                    }
                    ForEach(captionTracks) { track in
                        Rectangle()
                            .fill(Color.white.opacity(0.08))
                            .frame(height: 0.5)
                            .padding(.horizontal, 16)
                        captionChoiceRow(
                            label: captionDisplayLabel(track),
                            selected: trackId == track.id,
                            a11y: captionFullLabel(track)
                        ) {
                            selectCaption(track.id)
                        }
                    }
                }
            }
            .frame(height: listHeight)
            .background(Color.black.opacity(0.72), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            Spacer().frame(height: 16)
            Toggle(isOn: Binding(get: { captionLarge }, set: { _ in captionLarge.toggle() })) {
                Text(en ? "Large captions" : "字幕大字号")
                    .font(.system(size: 15 * scale))
                    .foregroundStyle(Color.white)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .toggleStyle(.switch)
            .tint(c.blue)
            .padding(.horizontal, 16)
            .frame(height: 52)
            .background(Color.black.opacity(0.72), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .accessibilityLabel(en ? "Large captions" : "字幕大字号")
        }
        .frame(width: width)
    }

    private func captionChoiceRow(label: String, selected: Bool, a11y: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 15 * scale, weight: selected ? .semibold : .regular))
                .foregroundStyle(selected ? c.blue : Color.white)
                .multilineTextAlignment(.leading)
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .frame(minHeight: 52)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(a11y)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func moreSideContent(width: CGFloat, safeBottom: CGFloat) -> some View {
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 18) {
                if shareURL != nil || sourcePath != nil {
                    quickActionsRow(dark: true, boxSize: 52)
                }
                ratioSection()
                sidePreferencesCard()
            }
            .padding(.top, 16)
            .padding(.bottom, max(16, safeBottom + 12))
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(width: width)
    }

    private func quickActionsRow(dark: Bool, boxSize: CGFloat) -> some View {
        HStack(alignment: .top, spacing: 18) {
            if shareURL != nil {
                quickActionButton(icon: "square.and.arrow.up", label: en ? "Share" : "分享", dark: dark, boxSize: boxSize) {
                    shareSheetOpen = true
                }
            }
            if sourcePath != nil {
                quickActionButton(icon: "magnifyingglass", label: en ? "Search danmaku" : "搜索弹幕", dark: dark, boxSize: boxSize) {
                    panel = .none
                    showControls = false
                    danmakuSearchOpen = true
                }
            }
        }
    }

    private func quickActionButton(icon: String, label: String, dark: Bool, boxSize: CGFloat, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 6) {
                ZStack {
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(dark ? Color.white.opacity(0.14) : c.surface)
                        .overlay(
                            RoundedRectangle(cornerRadius: 14, style: .continuous)
                                .stroke(dark ? Color.clear : c.border, lineWidth: 0.5)
                        )
                    Image(systemName: icon)
                        .font(.system(size: 19 * min(max(scale, 0.9), 1.4), weight: .medium))
                        .foregroundStyle(dark ? Color.white : c.text)
                }
                .frame(width: boxSize, height: boxSize)
                Text(label)
                    .font(.system(size: 12 * scale, weight: .medium))
                    .foregroundStyle(dark ? Color.white.opacity(0.9) : c.secondary)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
            }
            .frame(minWidth: 44, minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }

    private func ratioSection() -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(en ? "Aspect ratio" : "视频比例")
                .font(.system(size: 13 * scale, weight: .semibold))
                .foregroundStyle(Color.white.opacity(0.72))
            HStack(spacing: 0) {
                ratioChoice("auto", label: en ? "Auto" : "自动")
                verticalHairline(dark: true)
                ratioChoice("4:3", label: "4:3")
                verticalHairline(dark: true)
                ratioChoice("16:9", label: "16:9")
            }
            .frame(height: 52)
            .background(Color.black.opacity(0.72), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
    }

    private func ratioChoice(_ value: String, label: String) -> some View {
        let selected = ratio == value
        return Button {
            ratio = value
        } label: {
            Text(label)
                .font(.system(size: 14 * scale, weight: selected ? .semibold : .regular))
                .foregroundStyle(selected ? c.blue : Color.white.opacity(0.82))
                .lineLimit(1)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func verticalHairline(dark: Bool) -> some View {
        Rectangle()
            .fill(dark ? Color.white.opacity(0.2) : c.border)
            .frame(width: 0.5, height: 18)
    }

    private func sidePreferencesCard() -> some View {
        VStack(spacing: 0) {
            panelToggleRow(icon: "play.square", title: en ? "Autoplay" : "自动开播", isOn: $autoplay, dark: true)
            rowDivider(dark: true)
            loopControlRow(dark: true)
            rowDivider(dark: true)
            panelToggleRow(icon: "arrow.left.and.right", title: en ? "Mirror" : "镜像翻转", isOn: $mirror, dark: true)
            rowDivider(dark: true)
            panelToggleRow(icon: "rectangle.inset.filled", title: en ? "Crop black bars" : "隐藏黑边", isOn: $hideBars, dark: true)
            rowDivider(dark: true)
            panelToggleRow(icon: "lightbulb", title: en ? "Lights off" : "关灯模式", isOn: $lightsOff, dark: true)
        }
        .background(Color.black.opacity(0.72), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func rowDivider(dark: Bool) -> some View {
        Rectangle()
            .fill(dark ? Color.white.opacity(0.1) : c.border)
            .frame(height: 0.5)
            .padding(.leading, 48)
            .padding(.trailing, 16)
    }

    private func rowIcon(_ icon: String, dark: Bool) -> some View {
        Image(systemName: icon)
            .font(.system(size: 18, weight: .medium))
            .foregroundStyle(dark ? Color.white.opacity(0.92) : c.text.opacity(0.86))
            .frame(width: 22)
            .accessibilityHidden(true)
    }

    private func rowTitle(_ title: String, dark: Bool) -> some View {
        Text(title)
            .font(.system(size: 15 * scale))
            .foregroundStyle(dark ? Color.white : c.text)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func panelToggleRow(icon: String?, title: String, isOn: Binding<Bool>, dark: Bool) -> some View {
        Toggle(isOn: isOn) {
            HStack(spacing: 10) {
                if let icon { rowIcon(icon, dark: dark) }
                rowTitle(title, dark: dark)
                Spacer(minLength: 8)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .toggleStyle(.switch)
        .tint(c.blue)
        .padding(.horizontal, 16)
        .frame(minHeight: 52)
        .accessibilityLabel(title)
    }

    @ViewBuilder
    private func adaptiveOptionRow<Options: View>(
        icon: String,
        title: String,
        dark: Bool,
        @ViewBuilder options: () -> Options
    ) -> some View {
        if scale >= 1.3 {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 10) {
                    rowIcon(icon, dark: dark)
                    rowTitle(title, dark: dark)
                    Spacer(minLength: 0)
                }
                HStack(spacing: 0) {
                    Spacer(minLength: 0)
                    options()
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 6)
            .frame(minHeight: 52)
        } else {
            HStack(spacing: 10) {
                rowIcon(icon, dark: dark)
                rowTitle(title, dark: dark)
                    .lineLimit(1)
                Spacer(minLength: 8)
                options()
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
        }
    }

    private func loopControlRow(dark: Bool) -> some View {
        adaptiveOptionRow(icon: "repeat", title: en ? "Loop" : "循环播放", dark: dark) {
            HStack(spacing: 0) {
                inlineChoice(label: en ? "This video" : "单集循环", selected: loop, dark: dark) { loop = true }
                verticalHairline(dark: dark)
                inlineChoice(label: en ? "Off" : "不循环", selected: !loop, dark: dark) { loop = false }
            }
        }
    }

    private func ratioControlRow(dark: Bool) -> some View {
        adaptiveOptionRow(icon: "aspectratio", title: en ? "Aspect ratio" : "视频比例", dark: dark) {
            HStack(spacing: 0) {
                inlineChoice(label: en ? "Auto" : "自动", selected: ratio == "auto", dark: dark) { ratio = "auto" }
                verticalHairline(dark: dark)
                inlineChoice(label: "4:3", selected: ratio == "4:3", dark: dark) { ratio = "4:3" }
                verticalHairline(dark: dark)
                inlineChoice(label: "16:9", selected: ratio == "16:9", dark: dark) { ratio = "16:9" }
            }
        }
    }

    private func inlineChoice(label: String, selected: Bool, dark: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 14 * scale, weight: selected ? .semibold : .regular))
                .foregroundStyle(selected ? c.blue : (dark ? Color.white.opacity(0.78) : c.secondary))
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
                .padding(.horizontal, 8)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func speedSideContent(width: CGFloat) -> some View {
        VStack(spacing: 0) {
            ForEach(rates.reversed(), id: \.self) { rate in
                let selected = abs(speed - rate) < 0.001
                Button {
                    applySpeed(rate)
                    closePanelAnimated()
                } label: {
                    Text(speedLabel(rate))
                        .font(.system(size: 15 * scale, weight: selected ? .semibold : .regular))
                        .foregroundStyle(selected ? c.blue : Color.white)
                        .frame(maxWidth: .infinity)
                        .frame(height: 48)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(speedLabel(rate))
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .padding(.vertical, 8)
        .frame(width: width)
        .background(Color.black.opacity(0.82), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func portraitDrawer(size: CGSize, safeBottom: CGFloat) -> some View {
        VStack(spacing: 0) {
            Capsule()
                .fill(c.borderStrong)
                .frame(width: 32, height: 4)
                .frame(maxWidth: .infinity)
                .frame(height: 34)
                .contentShape(Rectangle())
                .gesture(handleSwipeGesture())
                .accessibilityHidden(true)
            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 14) {
                    if shareURL != nil || sourcePath != nil {
                        quickActionsRow(dark: false, boxSize: 48)
                    }
                    portraitPreferencesCard()
                }
                .padding(.horizontal, 16)
                .padding(.top, 4)
                .padding(.bottom, max(16, safeBottom + 12))
                .background(
                    GeometryReader { proxy in
                        Color.clear.preference(key: DrawerScrollTopKey.self, value: proxy.frame(in: .named("drawerScroll")).minY)
                    }
                )
            }
            .coordinateSpace(name: "drawerScroll")
            .onPreferenceChange(DrawerScrollTopKey.self) { value in
                drawerAtTop = value >= -0.5
            }
            .simultaneousGesture(listSwipeGesture())
        }
        .background(
            c.bgSoft,
            in: UnevenRoundedRectangle(
                topLeadingRadius: 16,
                bottomLeadingRadius: 0,
                bottomTrailingRadius: 0,
                topTrailingRadius: 16,
                style: .continuous
            )
        )
        .accessibilityAddTraits(.isModal)
        .accessibilityAction(.escape) { closePanelAnimated() }
    }

    private func handleSwipeGesture() -> some Gesture {
        DragGesture(minimumDistance: 12).onEnded { value in
            let dy = value.translation.height
            let dx = value.translation.width
            if dy > 60 && abs(dy) > abs(dx) {
                closePanelAnimated()
            }
        }
    }

    private func listSwipeGesture() -> some Gesture {
        DragGesture(minimumDistance: 20).onEnded { value in
            let dy = value.translation.height
            let dx = value.translation.width
            if drawerAtTop && dy > 60 && abs(dy) > abs(dx) {
                closePanelAnimated()
            }
        }
    }

    private func portraitPreferencesCard() -> some View {
        VStack(spacing: 0) {
            speedSettingRow()
            rowDivider(dark: false)
            panelToggleRow(icon: "play.square", title: en ? "Autoplay" : "自动开播", isOn: $autoplay, dark: false)
            rowDivider(dark: false)
            loopControlRow(dark: false)
            if !captionTracks.isEmpty {
                rowDivider(dark: false)
                panelToggleRow(
                    icon: "captions.bubble",
                    title: en ? "Captions" : "字幕",
                    isOn: Binding(get: { trackId != "off" }, set: { _ in toggleCaptions() }),
                    dark: false
                )
            }
            rowDivider(dark: false)
            panelToggleRow(icon: "arrow.left.and.right", title: en ? "Mirror" : "镜像翻转", isOn: $mirror, dark: false)
            rowDivider(dark: false)
            ratioControlRow(dark: false)
            rowDivider(dark: false)
            panelToggleRow(icon: "rectangle.inset.filled", title: en ? "Crop black bars" : "隐藏黑边", isOn: $hideBars, dark: false)
            rowDivider(dark: false)
            panelToggleRow(icon: "lightbulb", title: en ? "Lights off" : "关灯模式", isOn: $lightsOff, dark: false)
        }
        .background(c.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .stroke(c.border, lineWidth: 0.5)
        )
    }

    private func rateText(_ rate: Float) -> String {
        let raw = String(format: "%g", rate)
        return rate.truncatingRemainder(dividingBy: 1) == 0 ? raw + ".0" : raw
    }

    private func speedSettingRow() -> some View {
        HStack(spacing: 10) {
            rowIcon("gauge.with.dots.needle.67percent", dark: false)
            rowTitle(en ? "Speed" : "倍速", dark: false)
                .lineLimit(1)
                .layoutPriority(1)
            speedSelector()
                .frame(maxWidth: .infinity)
                .frame(height: 44)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 52)
    }

    private func speedSelector() -> some View {
        GeometryReader { proxy in
            let optionWidth = max(44, proxy.size.width / 4)
            ScrollViewReader { reader in
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 0) {
                        ForEach(rates, id: \.self) { rate in
                            let selected = abs(speed - rate) < 0.001
                            Button {
                                applySpeed(rate)
                            } label: {
                                Text(rateText(rate))
                                    .font(.system(size: 14 * scale, weight: selected ? .semibold : .regular))
                                    .foregroundStyle(selected ? c.blue : c.secondary)
                                    .lineLimit(1)
                                    .minimumScaleFactor(0.8)
                                    .frame(width: optionWidth, height: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .overlay(alignment: .leading) {
                                if rate != rates.first {
                                    Rectangle()
                                        .fill(c.border)
                                        .frame(width: 0.5, height: 16)
                                }
                            }
                            .id(rate)
                            .accessibilityLabel(rateText(rate))
                            .accessibilityAddTraits(selected ? .isSelected : [])
                        }
                    }
                }
                .onAppear {
                    if speed < 1 {
                        reader.scrollTo(roundRate(speed), anchor: .center)
                    } else {
                        reader.scrollTo(roundRate(2), anchor: .trailing)
                    }
                }
                .onChange(of: speed) { _, next in
                    if next < 1 {
                        reader.scrollTo(roundRate(next), anchor: .center)
                    } else {
                        reader.scrollTo(roundRate(2), anchor: .trailing)
                    }
                }
            }
        }
    }

    private func roundRate(_ value: Float) -> Float {
        rates.min(by: { abs($0 - value) < abs($1 - value) }) ?? value
    }

    @ViewBuilder
    private func lockChips(
        landscape: Bool,
        safeLeading: CGFloat,
        safeTrailing: CGFloat,
        chromeVisible: Bool
    ) -> some View {
        let unlocking = locked
        let show = landscape && panel == .none && ((locked && showUnlock) || (!locked && chromeVisible))
        if show {
            VStack {
                Spacer(minLength: 0)
                HStack {
                    lockButton(unlocking: unlocking)
                        .padding(.leading, max(12, safeLeading))
                    Spacer(minLength: 0)
                    if unlocking {
                        lockButton(unlocking: unlocking)
                            .padding(.trailing, max(12, safeTrailing))
                    }
                }
                Spacer(minLength: 0)
            }
        }
    }

    private func lockButton(unlocking: Bool) -> some View {
        Button(action: toggleLock) {
            Image(systemName: unlocking ? "lock.open.fill" : "lock.fill")
                .font(.system(size: 16, weight: .medium))
                .foregroundStyle(Color.white)
                .frame(width: 44, height: 44)
                .background(Color.black.opacity(0.45), in: Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(unlocking ? (en ? "Unlock" : "解锁") : (en ? "Lock" : "锁定"))
    }

    private func audioStage(size: CGSize, safeBottom: CGFloat) -> some View {
        VStack(spacing: 0) {
            topBar(showTitle: false)
            Spacer(minLength: 8)
            if coverExpanded {
                let cover = min(220, min(size.width * 0.56, size.height * 0.32))
                coverButton(size: cover)
                if !name.isEmpty {
                    Text(name)
                        .font(.system(size: 16 * scale, weight: .semibold))
                        .foregroundStyle(c.text)
                        .lineLimit(2)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 24)
                        .padding(.top, 16)
                }
                audioLyrics
            } else {
                HStack(alignment: .center, spacing: 14) {
                    coverButton(size: 72)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(name)
                            .font(.system(size: 16 * scale, weight: .semibold))
                            .foregroundStyle(c.text)
                            .lineLimit(2)
                        if !lyrics.current.isEmpty {
                            Text(lyrics.current)
                                .font(.system(size: 13 * scale))
                                .foregroundStyle(c.tertiary)
                                .lineLimit(1)
                        }
                    }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 20)
            }
            if let errorText {
                Text(errorText)
                    .font(.system(size: 13 * scale))
                    .foregroundStyle(c.red)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 24)
                    .padding(.top, 8)
            } else if player == nil {
                Text("无法建立受控媒体流")
                    .font(.system(size: 13 * scale))
                    .foregroundStyle(c.secondary)
                    .padding(.top, 8)
            }
            Spacer(minLength: 8)
            audioDock(safeBottom: safeBottom)
        }
    }

    private func coverButton(size: CGFloat) -> some View {
        Button {
            coverExpanded.toggle()
        } label: {
            ZStack {
                RoundedRectangle(cornerRadius: coverExpanded ? 20 : 12, style: .continuous).fill(c.blueSoft)
                Image(systemName: "music.note")
                    .font(.system(size: coverExpanded ? 64 : 28, weight: .medium))
                    .foregroundStyle(c.blue)
            }
            .frame(width: size, height: size)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(coverExpanded ? (en ? "Collapse cover" : "收起封面") : (en ? "Enlarge cover" : "展开封面"))
    }

    @ViewBuilder
    private var audioLyrics: some View {
        if cues.isEmpty {
            EmptyView()
        } else if staticLyrics {
            ScrollView {
                Text(cues[0].text)
                    .font(.system(size: 14 * scale))
                    .foregroundStyle(c.text)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: .infinity)
            }
            .frame(maxHeight: 96)
            .padding(.horizontal, 24)
            .padding(.top, 16)
        } else {
            VStack(spacing: 6) {
                if reduceMotion {
                    if !lyrics.current.isEmpty {
                        Text(lyrics.current)
                            .font(.system(size: 14 * scale, weight: .semibold))
                            .foregroundStyle(c.text)
                    }
                } else {
                    lyricLine(lyrics.previous, current: false, index: lyrics.index - 1)
                    lyricLine(lyrics.current, current: true, index: lyrics.index)
                    lyricLine(lyrics.next, current: false, index: lyrics.index + 1)
                }
            }
            .padding(.horizontal, 24)
            .padding(.top, 16)
            .frame(height: 76)
        }
    }

    @ViewBuilder
    private func lyricLine(_ text: String, current: Bool, index: Int) -> some View {
        if text.isEmpty {
            Text(" ").font(.system(size: 14 * scale))
        } else {
            Button {
                if index >= 0, index < cues.count {
                    seek(to: cues[index].start)
                }
            } label: {
                Text(text)
                    .font(.system(size: 14 * scale, weight: current ? .semibold : .regular))
                    .foregroundStyle(current ? c.text : c.tertiary)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.plain)
            .disabled(index < 0 || index >= cues.count)
        }
    }

    private func audioDock(safeBottom: CGFloat) -> some View {
        VStack(spacing: 12) {
            timelineSlider(mono: true)
            HStack(spacing: 20) {
                Spacer(minLength: 0)
                skipButton(-15, "gobackward.15", en ? "Skip back 15 seconds" : "快退 15 秒")
                playButton(filled: true)
                skipButton(15, "goforward.15", en ? "Skip forward 15 seconds" : "快进 15 秒")
                Spacer(minLength: 0)
            }
            HStack(spacing: 10) {
                Image(systemName: "speaker.wave.2")
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(c.tertiary)
                    .accessibilityHidden(true)
                Slider(
                    value: Binding(
                        get: { Double(volume) },
                        set: {
                            volume = Float($0)
                            player?.volume = volume
                        }
                    ),
                    in: 0...1
                )
                .tint(c.blue)
                .accessibilityLabel(en ? "Volume" : "音量")
                speedMenu()
                cueMenu(lyrics: true)
            }
        }
        .padding(.horizontal, 20)
        .padding(.top, 8)
        .padding(.bottom, max(16, safeBottom + 8))
    }

    @ViewBuilder
    private func chrome(
        landscape: Bool,
        safeBottom: CGFloat,
        safeLeading: CGFloat,
        safeTrailing: CGFloat
    ) -> some View {
        VStack(spacing: 0) {
            if !locked {
                topBar(
                    showTitle: !isAudio,
                    onVideo: !isAudio,
                    safeLeading: safeLeading,
                    safeTrailing: safeTrailing
                )
            }
            Spacer(minLength: 0)
            if !isAudio {
                videoDock(
                    landscape: landscape,
                    safeBottom: safeBottom,
                    safeLeading: safeLeading,
                    safeTrailing: safeTrailing
                )
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .allowsHitTesting(true)
    }

    private func topBar(
        showTitle: Bool,
        onVideo: Bool = false,
        safeLeading: CGFloat = 0,
        safeTrailing: CGFloat = 0
    ) -> some View {
        let tint = onVideo ? Color.white : c.text
        return HStack(spacing: 4) {
            XIconButton(systemName: "chevron.left", label: en ? "Back" : "返回", tint: tint) {
                if fullscreen {
                    fullscreen = false
                } else {
                    dismissPreview()
                }
            }
            if showTitle {
                Text(name).font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(tint)
                    .lineLimit(1)
            }
            Spacer(minLength: 8)
            if let shareURL, !onVideo {
                ShareLink(item: shareURL) {
                    Image(systemName: "square.and.arrow.up")
                        .font(.system(size: 16, weight: .medium))
                        .foregroundStyle(tint)
                        .frame(width: 44, height: 44)
                }
            }
            if onVideo {
                XIconButton(systemName: "ellipsis", label: en ? "More" : "更多", size: 44, tint: tint) {
                    showControls = true
                    if panel == .more { closePanelAnimated() } else { setPanel(.more) }
                }
            }
        }
        .padding(.leading, 8 + (onVideo ? safeLeading : 0))
        .padding(.trailing, 8 + (onVideo ? safeTrailing : 0))
        .padding(.top, 8)
        .background(
            LinearGradient(
                colors: [onVideo ? Color.black.opacity(0.55) : c.bg.opacity(0.72), Color.clear],
                startPoint: .top,
                endPoint: .bottom
            )
        )
    }

    private func playButton(filled: Bool) -> some View {
        Button(action: togglePlay) {
            Image(systemName: playing ? "pause.fill" : (ended ? "arrow.counterclockwise" : "play.fill"))
                .font(.system(size: filled ? 18 : 16, weight: .semibold))
                .foregroundStyle(filled ? c.primaryForeground : Color.white)
                .frame(width: filled ? 56 : 44, height: filled ? 56 : 44)
                .background(filled ? c.primary : Color.clear, in: Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(playing ? (en ? "Pause" : "暂停") : (ended ? (en ? "Replay" : "重播") : (en ? "Play" : "播放")))
    }

    @ViewBuilder
    private func timelineSlider(mono: Bool, showTimes: Bool = true, onVideo: Bool = false) -> some View {
        let color = onVideo ? Color.white : (mono ? c.tertiary : c.text)
        if showTimes {
            HStack(spacing: 8) {
                Text(formatClock(current))
                    .font(.system(size: 12 * scale, design: .monospaced))
                    .foregroundStyle(color)
                    .frame(minWidth: 40, alignment: .leading)
                seekSlider(onVideo: onVideo)
                Text(formatClock(duration))
                    .font(.system(size: 12 * scale, design: .monospaced))
                    .foregroundStyle(color)
                    .frame(minWidth: 40, alignment: .trailing)
            }
            .accessibilityElement(children: .contain)
        } else {
            seekSlider(onVideo: onVideo)
        }
    }

    private func seekSlider(onVideo: Bool) -> some View {
        GeometryReader { geo in
            let width = max(geo.size.width, 1)
            let frac = CGFloat(duration > 0 ? min(1, max(0, current / duration)) : 0)
            let track = onVideo ? Color.white.opacity(0.32) : c.border
            ZStack(alignment: .leading) {
                Capsule()
                    .fill(track)
                    .frame(height: 3)
                Capsule()
                    .fill(c.blue)
                    .frame(width: max(3, width * frac), height: 3)
                Circle()
                    .fill(c.blue)
                    .frame(width: 14, height: 14)
                    .offset(x: (width - 14) * frac)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(Rectangle())
            .highPriorityGesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { value in
                        applySeekBar(x: value.location.x, width: width, ended: false)
                    }
                    .onEnded { value in
                        applySeekBar(x: value.location.x, width: width, ended: true)
                    }
            )
        }
        .frame(height: 44)
        .opacity(duration > 0 ? 1 : 0.4)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(en ? "Seek" : "进度")
        .accessibilityValue("\(formatClock(current)) / \(formatClock(duration))")
        .accessibilityAdjustableAction { direction in
            let step = max(10, duration * 0.05)
            switch direction {
            case .increment: seek(to: current + step)
            case .decrement: seek(to: current - step)
            default: break
            }
        }
    }

    private func applySeekBar(x: CGFloat, width: CGFloat, ended: Bool) {
        guard duration > 0 else { return }
        let next = Double(min(1, max(0, x / width))) * duration
        scrubbing = !ended
        showControls = true
        if ended {
            seek(to: next)
        } else {
            previewSeek(next)
        }
    }

    private func videoDock(
        landscape: Bool,
        safeBottom: CGFloat,
        safeLeading: CGFloat,
        safeTrailing: CGFloat
    ) -> some View {
        Group {
            if landscape {
                VStack(spacing: 4) {
                    timelineSlider(mono: false, showTimes: true, onVideo: true)
                    if !locked {
                        HStack(spacing: 4) {
                            playButton(filled: false)
                            danmakuToggle
                            if sourcePath != nil {
                                danmakuSearchButton
                            }
                            Spacer(minLength: 8)
                            if !captionTracks.isEmpty {
                                dockTextButton(en ? "Captions" : "字幕", on: panel == .captions || trackId != "off") {
                                    showControls = true
                                    if panel == .captions { closePanelAnimated() } else { setPanel(.captions) }
                                }
                            }
                            dockTextButton(speed == 1 ? (en ? "Speed" : "倍速") : speedLabel(speed), on: panel == .speed) {
                                showControls = true
                                if panel == .speed { closePanelAnimated() } else { setPanel(.speed) }
                            }
                        }
                    }
                }
            } else if !locked {
                HStack(spacing: 4) {
                    playButton(filled: false)
                    danmakuToggle
                    seekSlider(onVideo: true)
                        .frame(maxWidth: .infinity)
                    compactTimeLabel
                    XIconButton(
                        systemName: "arrow.up.left.and.arrow.down.right",
                        label: en ? "Full screen" : "全屏",
                        size: 44,
                        tint: .white
                    ) {
                        toggleFullscreen()
                    }
                }
            }
        }
        .padding(.leading, (landscape ? 12 : 8) + safeLeading)
        .padding(.trailing, (landscape ? 12 : 8) + safeTrailing)
        .padding(.top, 4)
        .padding(.bottom, landscape ? max(8, safeBottom) : (panel == .more ? 4 : max(4, safeBottom)))
        .background(
            LinearGradient(colors: [Color.black.opacity(0), Color.black.opacity(0.78)], startPoint: .top, endPoint: .bottom)
        )
    }

    private var compactTimeLabel: some View {
        let full = "\(formatClock(current))/\(formatClock(duration))"
        let compact = (scale > 1.25 || full.count > 11) ? formatClock(current) : full
        return Text(compact)
            .font(.system(size: 12 * scale, weight: .medium, design: .monospaced))
            .foregroundStyle(Color.white)
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .accessibilityLabel(en ? "Time" : "时间")
            .accessibilityValue("\(formatClock(current)) / \(formatClock(duration))")
    }

    private var danmakuToggle: some View {
        Button {
            guard !danmakuTracks.isEmpty else { return }
            danmakuOn.toggle()
        } label: {
            DanmakuToggleIcon(on: danmakuOn && !danmakuTracks.isEmpty)
                .foregroundStyle(danmakuOn && !danmakuTracks.isEmpty ? c.blue : Color.white.opacity(danmakuTracks.isEmpty ? 0.45 : 1))
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(danmakuTracks.isEmpty)
        .accessibilityLabel(danmakuOn ? (en ? "Hide danmaku" : "关闭弹幕") : (en ? "Show danmaku" : "开启弹幕"))
        .accessibilityAddTraits(danmakuOn && !danmakuTracks.isEmpty ? .isSelected : [])
    }

    private var danmakuSearchButton: some View {
        Button {
            showControls = true
            danmakuSearchOpen = true
        } label: {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 16, weight: .medium))
                .foregroundStyle(danmakuSearchOpen ? c.blue : Color.white)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(en ? "Search danmaku" : "搜索弹幕")
    }

    private func dockTextButton(_ title: String, on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 13 * scale, weight: .semibold))
                .foregroundStyle(on ? c.blue : Color.white)
                .frame(minWidth: 44, minHeight: 44)
                .padding(.horizontal, 4)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func speedMenu(light: Bool = false) -> some View {
        Button {
            speedOpen.toggle()
            showControls = true
        } label: {
            Text(speed == 1 ? (en ? "Speed" : "倍速") : speedLabel(speed))
                .font(.system(size: 13 * scale, weight: .semibold))
                .foregroundStyle(light ? Color.white : c.blue)
                .frame(minWidth: 40, minHeight: 40)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(en ? "Speed" : "倍速")
        .overlay(alignment: .bottom) {
            if speedOpen {
                speedPanel.fixedSize().offset(y: -8)
            }
        }
        .zIndex(speedOpen ? 2 : 0)
    }

    private var speedPanel: some View {
        VStack(spacing: 0) {
            ForEach(rates.reversed(), id: \.self) { rate in
                Button {
                    applySpeed(rate)
                    speedOpen = false
                } label: {
                    Text(speedLabel(rate))
                        .font(.system(size: 15 * scale, weight: speed == rate ? .semibold : .regular))
                        .frame(maxWidth: .infinity)
                        .frame(height: 48)
                        .foregroundStyle(speed == rate ? c.blue : Color.white)
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.vertical, 8)
        .frame(width: 128)
        .contentShape(Rectangle())
        .background(Color.black.opacity(0.82), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    @ViewBuilder
    private func cueMenu(lyrics: Bool, light: Bool = false) -> some View {
        if captionTracks.isEmpty {
            EmptyView()
        } else {
            Menu {
                Button(en ? "Off" : "关闭") { trackId = "off" }
                ForEach(captionTracks) { track in
                    let source = track.kind == "sidecar" ? (en ? "Sidecar" : "侧车") : (en ? "Embedded" : "内嵌")
                    let lang = track.lang.flatMap { $0.isEmpty ? nil : " · \($0)" } ?? ""
                    Button {
                        trackId = track.id
                    } label: {
                        if trackId == track.id {
                            Label("\(track.label)\(lang) · \(source)", systemImage: "checkmark")
                        } else {
                            Text("\(track.label)\(lang) · \(source)")
                        }
                    }
                }
            } label: {
                Text(lyrics ? (en ? "Lyrics" : "歌词") : (en ? "Captions" : "字幕"))
                    .font(.system(size: 13 * scale, weight: .semibold))
                    .foregroundStyle(light ? Color.white : c.blue)
                    .frame(minWidth: 40, minHeight: 40)
            }
            .accessibilityLabel(lyrics ? (en ? "Lyrics" : "歌词") : (en ? "Captions" : "字幕"))
        }
    }

    private func skipButton(_ seconds: Double, _ icon: String, _ label: String) -> some View {
        XIconButton(systemName: icon, label: label) { seek(by: seconds) }
    }

    private var videoZoomed: Bool { videoZoom > 1.02 || abs(videoPan.width) > 2 || abs(videoPan.height) > 2 }

    private func resetVideoTransform() {
        videoZoom = 1
        videoPan = .zero
        pinchBase = 1
        panAnchor = .zero
        pinching = false
    }

    private func clampVideoPan(_ pan: CGSize, zoom: CGFloat, size: CGSize) -> CGSize {
        let maxX = max(0, size.width * (zoom - 1) / 2)
        let maxY = max(0, size.height * (zoom - 1) / 2)
        return CGSize(
            width: pan.width.clamped(lo: -maxX, hi: maxX),
            height: pan.height.clamped(lo: -maxY, hi: maxY)
        )
    }

    private func seekSpan(for duration: Double) -> Double {
        min(max(duration, 15), 180)
    }

    private func previewSeek(_ seconds: Double) {
        current = seconds
        ended = false
        let now = CACurrentMediaTime()
        if abs(seconds - lastLiveSeek) < 0.12 && now - lastLiveSeekAt < 0.04 { return }
        lastLiveSeek = seconds
        lastLiveSeekAt = now
        let time = CMTime(seconds: seconds, preferredTimescale: 600)
        let slop = CMTime(seconds: 0.12, preferredTimescale: 600)
        player?.seek(to: time, toleranceBefore: slop, toleranceAfter: slop)
    }

    private func finishDragGesture() {
        if dragKind == .seek {
            seek(to: current)
            scrubbing = false
        }
        dragKind = .undecided
        gestureHud = nil
        panAnchor = videoPan
    }

    private func resetButtonBottom(landscape: Bool, chromeVisible: Bool, safeBottom: CGFloat) -> CGFloat {
        if !chromeVisible { return 36 }
        if landscape { return 96 + max(8, safeBottom) }
        if panel == .more { return 60 }
        return 52 + max(4, safeBottom)
    }

    private func resetVideoButton(landscape: Bool, chromeVisible: Bool, safeBottom: CGFloat) -> some View {
        Button(action: resetVideoTransform) {
            Text(en ? "Reset" : "还原画面")
                .font(.system(size: 13 * scale, weight: .semibold))
                .foregroundStyle(Color.white)
                .padding(.horizontal, 16)
                .frame(height: 36)
                .background(Color.black.opacity(0.58), in: Capsule())
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(en ? "Reset video size" : "还原画面")
        .padding(.bottom, resetButtonBottom(landscape: landscape, chromeVisible: chromeVisible, safeBottom: safeBottom))
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
        .zIndex(4)
    }

    private func gestureHudCard(_ item: PlayerGestureHud) -> some View {
        Group {
            switch item {
            case .seek(let cur, let dur, let delta):
                VStack(spacing: 8) {
                    Text(String(format: "%@%ds", delta >= 0 ? "+" : "−", abs(Int(delta.rounded()))))
                        .font(.system(size: 20 * scale, weight: .semibold, design: .rounded))
                    Text("\(formatClock(cur)) / \(formatClock(dur))")
                        .font(.system(size: 13 * scale, design: .monospaced))
                    GeometryReader { bar in
                        ZStack(alignment: .leading) {
                            Capsule().fill(Color.white.opacity(0.22))
                            Capsule()
                                .fill(c.blue)
                                .frame(width: bar.size.width * CGFloat(dur > 0 ? min(1, max(0, cur / dur)) : 0))
                        }
                    }
                    .frame(width: 188, height: 4)
                }
                .foregroundStyle(Color.white)
            case .volume(let value):
                meterHud(icon: volumeIcon(value), progress: CGFloat(value), label: "\(Int((value * 100).rounded()))%")
            case .brightness(let value):
                meterHud(icon: "sun.max.fill", progress: value, label: "\(Int((value * 100).rounded()))%")
            }
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 14)
        .background(Color.black.opacity(0.62), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .allowsHitTesting(false)
        .accessibilityElement(children: .combine)
    }

    private func volumeIcon(_ value: Float) -> String {
        if value < 0.01 { return "speaker.slash.fill" }
        if value < 0.34 { return "speaker.wave.1.fill" }
        if value < 0.67 { return "speaker.wave.2.fill" }
        return "speaker.wave.3.fill"
    }

    private func meterHud(icon: String, progress: CGFloat, label: String) -> some View {
        VStack(spacing: 10) {
            Image(systemName: icon)
                .font(.system(size: 18, weight: .semibold))
                .foregroundStyle(Color.white)
                .frame(height: 22)
            ZStack(alignment: .bottom) {
                Capsule().fill(Color.white.opacity(0.22))
                Capsule()
                    .fill(c.blue)
                    .frame(height: 88 * min(1, max(0, progress)))
            }
            .frame(width: 8, height: 88)
            Text(label)
                .font(.system(size: 13 * scale, weight: .semibold, design: .monospaced))
                .foregroundStyle(Color.white)
        }
        .frame(minWidth: 72)
    }

    private func videoPinchGesture(size: CGSize) -> some Gesture {
        MagnifyGesture()
            .onChanged { value in
                guard !locked else { return }
                if !pinching {
                    pinching = true
                    pinchBase = videoZoom
                    dragKind = .undecided
                    gestureHud = nil
                }
                let next = (pinchBase * value.magnification).clamped(lo: 1, hi: 4)
                videoZoom = next
                videoPan = clampVideoPan(videoPan, zoom: next, size: size)
            }
            .onEnded { _ in
                pinching = false
                pinchBase = videoZoom
                if videoZoom <= 1.02 {
                    resetVideoTransform()
                } else {
                    videoPan = clampVideoPan(videoPan, zoom: videoZoom, size: size)
                }
            }
    }

    private func videoGestures(size: CGSize) -> some Gesture {
        let tap = TapGesture().onEnded {
            if locked {
                showUnlock.toggle()
                return
            }
            if overlayOpen {
                closeOverlays()
                return
            }
            showControls.toggle()
        }
        let doubleTap = TapGesture(count: 2).onEnded {
            if locked { return }
            if overlayOpen {
                closeOverlays()
                return
            }
            togglePlay()
        }
        let drag = DragGesture(minimumDistance: 12)
            .onChanged { value in
                applyPlayerDrag(value, size: size)
            }
            .onEnded { _ in
                finishDragGesture()
            }
        let pressHold = LongPressGesture(minimumDuration: 0.45)
            .sequenced(before: DragGesture(minimumDistance: 0))
            .onChanged { value in
                guard !locked, !pinching, dragKind == .undecided else { return }
                if case .second(true, _) = value, player?.rate != 2 {
                    player?.rate = 2
                    hud = "2.0x"
                }
            }
            .onEnded { _ in
                guard !locked else { return }
                player?.rate = speed
                if playing { player?.play(); player?.rate = speed }
                if hud == "2.0x" { hud = nil }
            }
        return doubleTap.exclusively(before: tap).simultaneously(with: drag).simultaneously(with: pressHold)
    }

    private func applyPlayerDrag(_ value: DragGesture.Value, size: CGSize) {
        guard !locked, !pinching else { return }
        if value.startLocation.x < 24 { return }
        let dx = value.translation.width
        let dy = value.translation.height
        if dragKind == .undecided {
            guard sqrt(dx * dx + dy * dy) >= 12 else { return }
            if videoZoomed {
                dragKind = .pan
                panAnchor = videoPan
            } else if abs(dx) >= abs(dy) {
                dragKind = .seek
                seekAnchor = current
                scrubbing = true
                showControls = true
            } else if value.startLocation.x < size.width * 0.5 {
                dragKind = .brightness
                if savedBrightness == nil { savedBrightness = UIScreen.main.brightness }
                brightnessAnchor = UIScreen.main.brightness
            } else {
                dragKind = .volume
                volumeAnchor = volume
            }
        }
        let reach = max(size.height * 0.7, 1)
        switch dragKind {
        case .seek:
            let delta = Double(dx / max(size.width, 1)) * seekSpan(for: duration)
            let next = max(0, min(duration, seekAnchor + delta))
            gestureHud = .seek(current: next, duration: duration, delta: delta)
            previewSeek(next)
        case .brightness:
            let next = (brightnessAnchor + CGFloat(-dy) / reach).clamped(lo: 0.05, hi: 1)
            UIScreen.main.brightness = next
            gestureHud = .brightness(next)
        case .volume:
            let next = (CGFloat(volumeAnchor) + CGFloat(-dy) / reach).clamped(lo: 0, hi: 1)
            volume = Float(next)
            player?.volume = Float(next)
            gestureHud = .volume(Float(next))
        case .pan:
            videoPan = clampVideoPan(
                CGSize(width: panAnchor.width + dx, height: panAnchor.height + dy),
                zoom: videoZoom,
                size: size
            )
        case .undecided:
            break
        }
    }

    private func togglePlay() {
        guard let player else { return }
        if ended {
            player.seek(to: .zero)
            ended = false
        }
        if playing { player.pause() } else { player.play(); player.rate = speed }
        playing = player.rate > 0
        showControls = true
    }

    private func toggleFullscreen() {
        if !fullscreen {
            if let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first {
                restoreLandscape = scene.effectiveGeometry.interfaceOrientation.isLandscape
            }
        }
        fullscreen.toggle()
        showControls = true
    }

    private func seek(by seconds: Double) {
        seek(to: max(0, min(duration, current + seconds)))
        hud = String(format: "%@%.0fs", seconds < 0 ? "" : "+", seconds)
    }

    private func seek(to seconds: Double) {
        let next = max(0, min(duration, seconds))
        player?.seek(to: CMTime(seconds: next, preferredTimescale: 600))
        current = next
        ended = false
    }

    private func applySpeed(_ rate: Float) {
        speed = rate
        if playing { player?.rate = rate }
        hud = rate == 1 ? (en ? "Normal" : "正常") : String(format: "%gx", rate)
    }

    private func runDanmakuSearch(_ nextQuery: String, auto: Bool) async {
        guard !isAudio, let sourcePath, let repository else { return }
        let gen = searchGeneration
        danmakuStatus = .searching
        do {
            let body = try await repository.searchDanmaku(path: sourcePath, q: nextQuery)
            guard gen == searchGeneration else { return }
            danmakuQuery = body.query
            danmakuResults = body.results
            danmakuSuggestedId = body.suggested?.id
            if body.results.isEmpty {
                danmakuStatus = .empty
                return
            }
            danmakuStatus = .ready
            if auto, let suggested = body.suggested, danmakuTracks.isEmpty {
                danmakuSyncingId = suggested.id
                danmakuStatus = .syncing
                do {
                    _ = try await repository.syncDanmaku(path: sourcePath, repo: suggested.repo, file: suggested.file)
                    guard gen == searchGeneration else { return }
                    await reloadDanmakuTracks()
                    danmakuStatus = .ready
                } catch {
                    guard gen == searchGeneration else { return }
                    danmakuStatus = .error
                }
                danmakuSyncingId = nil
            }
        } catch {
            guard gen == searchGeneration else { return }
            danmakuStatus = .error
        }
    }

    private func pickDanmaku(_ hit: DanmakuHit) async {
        guard let sourcePath, let repository else { return }
        let gen = searchGeneration
        danmakuSyncingId = hit.id
        danmakuStatus = .syncing
        do {
            _ = try await repository.syncDanmaku(path: sourcePath, repo: hit.repo, file: hit.file)
            guard gen == searchGeneration else { return }
            await reloadDanmakuTracks()
            danmakuSearchOpen = false
            danmakuStatus = .ready
        } catch {
            guard gen == searchGeneration else { return }
            danmakuStatus = .error
        }
        danmakuSyncingId = nil
    }

    private func reloadDanmakuTracks() async {
        guard let sourcePath, let repository else { return }
        let list = await repository.listCueTracks(path: sourcePath)
        tracks = list
        danmakuOn = MediaCues.defaultDanmakuTrack(list) != nil
    }

    private func setup() async {
        errorText = nil
        switch info {
        case .nodeHLS(let api, let path):
            do {
                let proxy = try NodeMediaProxy(api: api, path: path)
                mediaProxy = proxy
                let url = try await proxy.start()
                guard !Task.isCancelled, mediaProxy === proxy else { proxy.stop(); return }
                attach(asset: AVURLAsset(url: url))
            } catch {
                guard !Task.isCancelled else { return }
                mediaProxy?.stop()
                mediaProxy = nil
                errorText = en ? "Could not start local media proxy" : "无法启动本地媒体代理"
            }
        case .url(let url):
            attach(asset: AVURLAsset(url: url))
        case nil:
            errorText = en ? "Media unavailable" : "无法获取媒体地址"
        }
    }

    private func attach(asset: AVURLAsset) {
        MediaPlaybackSession.activate(audioOnly: isAudio)
        let item = AVPlayerItem(asset: asset)
        let next = AVPlayer(playerItem: item)
        next.actionAtItemEnd = .pause
        next.volume = volume
        next.isMuted = false
        if autoplay {
            next.play()
            playing = true
        }
        let interval = CMTime(seconds: 0.25, preferredTimescale: 600)
        timeObserver = next.addPeriodicTimeObserver(forInterval: interval, queue: .main) { time in
            let now = numericSeconds(time) ?? time.seconds
            if !scrubbing { current = now.isFinite && now >= 0 ? now : 0 }
            duration = resolvedDuration(now: current, item: next.currentItem)
            if duration > 0 { ready = true }
        }
        endObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemDidPlayToEndTime,
            object: item,
            queue: .main
        ) { _ in
            if UserDefaults.standard.bool(forKey: "xgrass.player.loop") {
                next.seek(to: .zero)
                next.play()
                playing = true
                ended = false
                return
            }
            playing = false
            ended = true
        }
        statusObserver = item.observe(\.status, options: [.initial, .new]) { item, _ in
            DispatchQueue.main.async {
                guard player?.currentItem === item else { return }
                switch item.status {
                case .readyToPlay:
                    errorText = nil
                    duration = resolvedDuration(now: current, item: item)
                    ready = true
                case .failed:
                    playing = false
                    if let status = item.errorLog()?.events.last?.errorStatusCode, (400...599).contains(status) {
                        errorText = en ? "HLS request failed (HTTP \(status))" : "HLS 请求失败（HTTP \(status)）"
                    } else {
                        errorText = describeItemError(item.error)
                    }
                    ready = true
                default:
                    break
                }
            }
        }
        player = next
    }

    private func dismissPreview() {
        player?.pause()
        playing = false
        onBack()
    }

    private func teardown() {
        if let timeObserver, let player {
            player.removeTimeObserver(timeObserver)
        }
        if let endObserver {
            NotificationCenter.default.removeObserver(endObserver)
        }
        statusObserver?.invalidate()
        timeObserver = nil
        endObserver = nil
        statusObserver = nil
        playing = false
        ready = false
        let dyingPlayer = player
        player = nil
        dyingPlayer?.pause()
        let proxy = mediaProxy
        mediaProxy = nil
        if let savedBrightness {
            UIScreen.main.brightness = savedBrightness
            self.savedBrightness = nil
        }
        if needsOrientationRestore {
            applyInterfaceOrientation(landscape: restoreLandscape)
        }
        DispatchQueue.main.async {
            dyingPlayer?.replaceCurrentItem(with: nil)
            proxy?.stop()
            MediaPlaybackSession.deactivate()
        }
    }

    private var needsOrientationRestore: Bool {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else {
            return false
        }
        return scene.effectiveGeometry.interfaceOrientation.isLandscape != restoreLandscape
    }

    private func applyInterfaceOrientation(landscape: Bool) {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else { return }
        let isLandscape = scene.effectiveGeometry.interfaceOrientation.isLandscape
        guard isLandscape != landscape else { return }
        let mask: UIInterfaceOrientationMask = landscape ? .landscape : .portrait
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: mask)) { _ in }
    }

    private func describeItemError(_ error: Error?) -> String {
        guard let error else {
            return en ? "Could not play this HLS stream" : "无法播放此 HLS 流"
        }
        var current: NSError? = error as NSError
        while let err = current {
            let text = err.localizedDescription.trimmingCharacters(in: .whitespacesAndNewlines)
            if err.domain == "XgrassMedia" || text.contains("HTTP") || text.contains("节点") {
                return text
            }
            current = err.userInfo[NSUnderlyingErrorKey] as? NSError
        }
        let raw = (error as NSError).localizedDescription
        if raw == "打不开" || raw.isEmpty {
            return en ? "Could not play this HLS stream" : "无法播放此 HLS 流"
        }
        return raw
    }

    private func speedLabel(_ rate: Float) -> String {
        rate.truncatingRemainder(dividingBy: 1) == 0
            ? String(format: "%.1fx", rate)
            : String(format: "%gx", rate)
    }

    private func formatClock(_ seconds: Double) -> String {
        guard seconds.isFinite, seconds >= 0 else { return "00:00" }
        let total = Int(seconds)
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        if h > 0 { return String(format: "%d:%02d:%02d", h, m, s) }
        return String(format: "%02d:%02d", m, s)
    }

    private func numericSeconds(_ time: CMTime?) -> Double? {
        guard let time, time.isNumeric else { return nil }
        let value = time.seconds
        guard value.isFinite, value > 0 else { return nil }
        return value
    }

    private func seekableEnd(of item: AVPlayerItem?) -> Double {
        guard let last = item?.seekableTimeRanges.last else { return 0 }
        let range = last.timeRangeValue
        let end = range.start.seconds + range.duration.seconds
        return end.isFinite && end > 0 ? end : 0
    }

    private func resolvedDuration(now: Double, item: AVPlayerItem?) -> Double {
        let values = [
            numericSeconds(item?.duration) ?? 0,
            seekableEnd(of: item),
            mediaProxy?.playlistDuration ?? 0,
            now.isFinite && now > 0 ? now : 0,
        ]
        return values.max() ?? 0
    }
}

private extension CGFloat {
    func clamped(lo: CGFloat, hi: CGFloat) -> CGFloat { Swift.min(hi, Swift.max(lo, self)) }
}
