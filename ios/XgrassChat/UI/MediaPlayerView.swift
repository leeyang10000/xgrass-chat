import SwiftUI
import AVKit
import AVFoundation
import UIKit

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
    @State private var settingsOpen = false
    @State private var settingsMore = false
    @State private var cueOpen = false
    @AppStorage("xgrass.player.mirror") private var mirror = false
    @AppStorage("xgrass.player.loop") private var loop = false
    @AppStorage("xgrass.player.autoplay") private var autoplay = false
    @AppStorage("xgrass.player.ratio") private var ratio = "auto"
    @AppStorage("xgrass.player.hideBars") private var hideBars = false
    @AppStorage("xgrass.player.lightsOff") private var lightsOff = false
    @AppStorage("xgrass.player.playbackMode") private var playbackMode = "pause"
    @AppStorage("xgrass.player.captionLarge") private var captionLarge = false
    @State private var hud: String? = nil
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
            ZStack {
                lightsOff && !isAudio ? Color.black : c.bg
                if let player, !isAudio {
                    videoLayer(player: player)
                    DanmakuOverlay(
                        items: danmakuItems,
                        time: current,
                        playing: playing,
                        enabled: danmakuOn,
                        reduceMotion: reduceMotion
                    )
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
                            .padding(.bottom, chromeVisible && !locked ? 132 : 28)
                            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                            .allowsHitTesting(false)
                    }
                } else {
                    audioStage(size: geo.size, safeBottom: geo.safeAreaInsets.bottom)
                }
                if !isAudio {
                    Color.clear
                        .contentShape(Rectangle())
                        .gesture(videoGestures(size: geo.size))
                }
                if player != nil && !ready && errorText == nil {
                    ProgressView()
                }
                if let errorText, !isAudio {
                    Text(errorText)
                        .font(.system(size: 13 * scale))
                        .foregroundStyle(c.red)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 16).padding(.vertical, 10)
                        .background(c.surface.opacity(0.92), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .padding(.horizontal, 24)
                }
                if let hud {
                    Text(hud)
                        .font(.system(size: 14 * scale, weight: .semibold))
                        .foregroundStyle(c.text)
                        .padding(.horizontal, 14).padding(.vertical, 8)
                        .background(c.surface.opacity(0.88), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                }
                if chromeVisible && !(overlayOpen && fullscreen) {
                    chrome(safeBottom: geo.safeAreaInsets.bottom)
                }
                if !isAudio {
                    if !(overlayOpen && fullscreen) {
                        lockChips(
                            landscape: fullscreen,
                            safeLeading: geo.safeAreaInsets.leading,
                            safeTrailing: geo.safeAreaInsets.trailing
                        )
                    }
                    playerOverlays(
                        landscape: fullscreen,
                        size: geo.size,
                        safeTrailing: geo.safeAreaInsets.trailing,
                        safeBottom: geo.safeAreaInsets.bottom
                    )
                }
            }
            .statusBarHidden(fullscreen && !isAudio)
            .persistentSystemOverlays(fullscreen && !isAudio ? .hidden : .automatic)
            .ignoresSafeArea(edges: fullscreen && !isAudio ? .all : [])
        }
        .task { await setup() }
        .onDisappear { teardown() }
        .onChange(of: fullscreen) { _, on in
            applyInterfaceOrientation(landscape: on && !isAudio ? true : restoreLandscape && !isAudio)
        }
        .task(id: "\(showControls)-\(playing)-\(locked)-\(isAudio)-\(danmakuSearchOpen)-\(speedOpen)-\(settingsOpen)-\(cueOpen)") {
            guard showControls, playing, !isAudio, !locked, !danmakuSearchOpen, !speedOpen, !settingsOpen, !cueOpen else { return }
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            if playing && !locked && !danmakuSearchOpen && !speedOpen && !settingsOpen && !cueOpen { showControls = false }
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

    private var chromeVisible: Bool {
        isAudio || (!locked && (showControls || !playing))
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

    private var overlayOpen: Bool { speedOpen || settingsOpen || cueOpen }

    private func closeOverlays() {
        speedOpen = false
        settingsOpen = false
        settingsMore = false
        cueOpen = false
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

    @ViewBuilder
    private func lockChips(landscape: Bool, safeLeading: CGFloat, safeTrailing: CGFloat) -> some View {
        let unlocking = locked
        let show = landscape && ((locked && showUnlock) || (!locked && chromeVisible))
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

    @ViewBuilder
    private func playerOverlays(landscape: Bool, size: CGSize, safeTrailing: CGFloat, safeBottom: CGFloat) -> some View {
        let panelWidth = min(360, max(280, size.width * 0.44))
        Group {
            if overlayOpen {
                Color.black.opacity(0.18)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .contentShape(Rectangle())
                    .onTapGesture { closeOverlays() }
            }
            if speedOpen && landscape {
                speedPanel
                    .padding(.trailing, max(10, safeTrailing))
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .trailing)
            }
            if cueOpen && landscape {
                captionsPanel
                    .frame(width: panelWidth)
                    .padding(.trailing, max(10, safeTrailing))
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .trailing)
            }
            if settingsOpen {
                settingsPanel(width: panelWidth, landscape: landscape, safeBottom: safeBottom)
                    .padding(.trailing, landscape ? max(10, safeTrailing) : 0)
                    .frame(
                        maxWidth: .infinity,
                        maxHeight: .infinity,
                        alignment: landscape ? .trailing : .bottom
                    )
            }
        }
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
    private func chrome(safeBottom: CGFloat) -> some View {
        VStack(spacing: 0) {
            if !locked {
                topBar(showTitle: !isAudio, onVideo: !isAudio)
            }
            Spacer(minLength: 0)
            if !isAudio { videoDock(safeBottom: safeBottom) }
        }
        .allowsHitTesting(true)
    }

    private func topBar(showTitle: Bool, onVideo: Bool = false) -> some View {
        let tint = onVideo ? Color.white : c.text
        return HStack(spacing: 4) {
            XIconButton(systemName: "chevron.left", label: en ? "Back" : "返回", tint: tint) {
                if fullscreen {
                    fullscreen = false
                } else {
                    onBack()
                }
            }
            if showTitle {
                Text(name).font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(tint)
                    .lineLimit(1)
            }
            Spacer(minLength: 8)
            if let shareURL {
                ShareLink(item: shareURL) {
                    Image(systemName: "square.and.arrow.up")
                        .font(.system(size: 16, weight: .medium))
                        .foregroundStyle(tint)
                        .frame(width: 44, height: 44)
                }
            }
            if onVideo {
                XIconButton(systemName: "ellipsis", label: en ? "More" : "更多", size: 44, tint: tint) {
                    settingsOpen.toggle()
                    settingsMore = false
                    speedOpen = false
                    cueOpen = false
                    showControls = true
                }
            }
        }
        .padding(.horizontal, 8)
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
                seekSlider
                Text(formatClock(duration))
                    .font(.system(size: 12 * scale, design: .monospaced))
                    .foregroundStyle(color)
                    .frame(minWidth: 40, alignment: .trailing)
            }
            .accessibilityElement(children: .contain)
        } else {
            seekSlider
                .accessibilityLabel(en ? "Seek" : "进度")
        }
    }

    private var seekSlider: some View {
        Slider(
            value: Binding(get: { current }, set: { current = $0 }),
            in: 0...max(duration, 0.001),
            onEditingChanged: seekEnded
        )
        .tint(c.blue)
        .disabled(duration <= 0)
    }

    private func videoDock(safeBottom: CGFloat) -> some View {
        let landscape = fullscreen
        return VStack(spacing: 4) {
            if landscape {
                timelineSlider(mono: false, showTimes: true, onVideo: true)
            } else {
                timelineSlider(mono: false, showTimes: false, onVideo: true)
            }
            if !locked {
                HStack(spacing: 4) {
                    playButton(filled: false)
                    danmakuToggle
                    if landscape, sourcePath != nil {
                        danmakuSearchButton
                    }
                    Spacer(minLength: 8)
                    if landscape {
                        if !captionTracks.isEmpty {
                            dockTextButton(en ? "Captions" : "字幕", on: cueOpen || trackId != "off") {
                                cueOpen.toggle()
                                speedOpen = false
                                settingsOpen = false
                                showControls = true
                            }
                        }
                        dockTextButton(speed == 1 ? (en ? "Speed" : "倍速") : speedLabel(speed), on: speedOpen) {
                            speedOpen.toggle()
                            cueOpen = false
                            settingsOpen = false
                            showControls = true
                        }
                    } else {
                        Text("\(formatClock(current)) / \(formatClock(duration))")
                            .font(.system(size: 12 * scale, weight: .medium, design: .monospaced))
                            .foregroundStyle(Color.white)
                        XIconButton(
                            systemName: "arrow.up.left.and.arrow.down.right",
                            label: en ? "Full screen" : "全屏",
                            size: 40,
                            tint: .white
                        ) {
                            toggleFullscreen()
                        }
                    }
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, 4)
        .padding(.bottom, max(8, safeBottom))
        .background(
            LinearGradient(colors: [Color.black.opacity(0), Color.black.opacity(0.78)], startPoint: .top, endPoint: .bottom)
        )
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
    }

    private func speedMenu(light: Bool = false) -> some View {
        Button {
            speedOpen.toggle()
            settingsOpen = false
            cueOpen = false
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

    private var captionsPanel: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(en ? "Captions" : "字幕")
                .font(.system(size: 13 * scale))
                .foregroundStyle(Color.white.opacity(0.55))
            VStack(spacing: 0) {
                captionRow(en ? "Off" : "关闭", selected: trackId == "off") { trackId = "off" }
                ForEach(captionTracks) { track in
                    captionRow(track.label, selected: trackId == track.id) { trackId = track.id }
                }
            }
            .background(Color.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            overlayToggleRow(icon: nil, title: en ? "Large captions" : "字幕大字号", on: captionLarge) {
                captionLarge.toggle()
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .background(Color.black.opacity(0.82), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func captionRow(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 15 * scale, weight: selected ? .semibold : .regular))
                .foregroundStyle(selected ? c.blue : Color.white)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14)
                .frame(height: 48)
        }
        .buttonStyle(.plain)
    }

    private func settingsPanel(width: CGFloat, landscape: Bool, safeBottom: CGFloat = 0) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if settingsMore {
                Button { settingsMore = false } label: {
                    overlayRow(icon: "chevron.left", title: en ? "Back" : "返回") {
                        EmptyView()
                    }
                }
                .buttonStyle(.plain)
                settingsSection(en ? "Playback" : "播放方式") {
                    HStack(spacing: 16) {
                        textChoice(en ? "Play next" : "自动切集", on: playbackMode == "continue") { playbackMode = "continue" }
                        textChoice(en ? "Pause when finished" : "播完暂停", on: playbackMode == "pause") { playbackMode = "pause" }
                    }
                }
                settingsSection(en ? "Aspect ratio" : "视频比例") {
                    HStack(spacing: 16) {
                        textChoice(en ? "Auto" : "自动", on: ratio == "auto") { ratio = "auto" }
                        textChoice("4:3", on: ratio == "4:3") { ratio = "4:3" }
                        textChoice("16:9", on: ratio == "16:9") { ratio = "16:9" }
                    }
                }
                settingsSection(en ? "Other" : "其他设置") {
                    VStack(alignment: .leading, spacing: 0) {
                        overlayCheckRow(en ? "Crop black bars" : "隐藏黑边", hideBars) { hideBars.toggle() }
                        overlayCheckRow(en ? "Lights off" : "关灯模式", lightsOff) { lightsOff.toggle() }
                        overlayToggleRow(icon: "play.square", title: en ? "Autoplay" : "自动开播", on: autoplay) { autoplay.toggle() }
                    }
                }
            } else {
                if !landscape {
                    overlayRow(icon: "gauge.with.dots.needle.67percent", title: en ? "Speed" : "倍速") {
                        HStack(spacing: 16) {
                            ForEach(rates.filter { $0 >= 1 }, id: \.self) { rate in
                                textChoice(speedLabel(rate), on: speed == rate) { applySpeed(rate) }
                            }
                        }
                    }
                }
                overlayToggleRow(
                    icon: "forward.end",
                    title: en ? "Play next" : "自动连播",
                    on: playbackMode == "continue"
                ) {
                    playbackMode = playbackMode == "continue" ? "pause" : "continue"
                }
                overlayRow(icon: "repeat", title: en ? "Loop" : "循环播放") {
                    HStack(spacing: 16) {
                        textChoice(en ? "This video" : "单集循环", on: loop) { loop = true }
                        textChoice(en ? "Off" : "不循环", on: !loop) { loop = false }
                    }
                }
                if !captionTracks.isEmpty && !landscape {
                    overlayToggleRow(icon: "captions.bubble", title: en ? "Captions" : "字幕", on: trackId != "off") {
                        trackId = trackId == "off" ? (captionTracks.first?.id ?? "off") : "off"
                    }
                }
                if sourcePath != nil {
                    overlayChevronRow(icon: "text.bubble", title: en ? "Danmaku settings" : "弹幕设置") {
                        settingsOpen = false
                        danmakuSearchOpen = true
                    }
                }
                overlayToggleRow(icon: "arrow.left.and.right", title: en ? "Mirror" : "镜像翻转", on: mirror) {
                    mirror.toggle()
                }
                overlayChevronRow(icon: "slider.horizontal.3", title: en ? "More playback settings" : "更多播放设置") {
                    settingsMore = true
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, landscape ? 10 : 8)
        .padding(.bottom, landscape ? 10 : max(10, safeBottom + 4))
        .frame(width: landscape ? width : nil, alignment: .leading)
        .frame(maxWidth: landscape ? width : .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .background(
            Color.black.opacity(0.82),
            in: UnevenRoundedRectangle(
                topLeadingRadius: landscape ? 12 : 16,
                bottomLeadingRadius: landscape ? 12 : 0,
                bottomTrailingRadius: landscape ? 12 : 0,
                topTrailingRadius: landscape ? 12 : 16,
                style: .continuous
            )
        )
    }

    private func overlayRow<Trailing: View>(icon: String?, title: String, @ViewBuilder trailing: () -> Trailing) -> some View {
        HStack(spacing: 10) {
            if let icon {
                Image(systemName: icon)
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(Color.white.opacity(0.92))
                    .frame(width: 22)
            }
            Text(title)
                .font(.system(size: 15 * scale))
                .foregroundStyle(Color.white)
                .lineLimit(1)
            Spacer(minLength: 8)
            trailing()
        }
        .frame(minHeight: 50)
        .contentShape(Rectangle())
    }

    private func overlayToggleRow(icon: String?, title: String, on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            overlayRow(icon: icon, title: title) {
                Capsule()
                    .fill(on ? c.blue : Color.white.opacity(0.28))
                    .frame(width: 40, height: 24)
                    .overlay(alignment: on ? .trailing : .leading) {
                        Circle().fill(Color.white).frame(width: 20, height: 20).padding(2)
                    }
            }
        }
        .buttonStyle(.plain)
    }

    private func overlayChevronRow(icon: String, title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            overlayRow(icon: icon, title: title) {
                Image(systemName: "chevron.right")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Color.white.opacity(0.45))
            }
        }
        .buttonStyle(.plain)
    }

    private func overlayCheckRow(_ label: String, _ on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            overlayRow(icon: on ? "checkmark.square.fill" : "square", title: label) {
                EmptyView()
            }
        }
        .buttonStyle(.plain)
    }

    private func textChoice(_ label: String, on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 14 * scale, weight: on ? .semibold : .regular))
                .foregroundStyle(on ? c.blue : Color.white.opacity(0.78))
                .lineLimit(1)
                .fixedSize()
        }
        .buttonStyle(.plain)
    }

    private func settingsSection<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.system(size: 12, weight: .medium)).foregroundStyle(Color.white.opacity(0.55))
            content()
        }
        .padding(.vertical, 8)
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
            togglePlay()
        }
        let doubleTap = TapGesture(count: 2).onEnded {
            if locked { return }
            toggleFullscreen()
        }
        let drag = DragGesture(minimumDistance: 16).onChanged { value in
            if locked { return }
            if value.startLocation.x < 24 { return }
            let dy = value.translation.height
            let dx = value.translation.width
            guard abs(dy) > abs(dx) else { return }
            let frac = (-dy / max(size.height, 1)).clamped(lo: -1, hi: 1)
            if value.startLocation.x < size.width * 0.42 {
                if savedBrightness == nil { savedBrightness = UIScreen.main.brightness }
                let next = (UIScreen.main.brightness + frac).clamped(lo: 0.05, hi: 1)
                UIScreen.main.brightness = next
                hud = en ? "Brightness \(Int(next * 100))%" : "亮度 \(Int(next * 100))%"
            } else if value.startLocation.x > size.width * 0.58 {
                let next = (CGFloat(player?.volume ?? 1) + frac).clamped(lo: 0, hi: 1)
                player?.volume = Float(next)
                volume = Float(next)
                hud = en ? "Volume \(Int(next * 100))%" : "音量 \(Int(next * 100))%"
            }
        }
        let pressHold = LongPressGesture(minimumDuration: 0.45)
            .sequenced(before: DragGesture(minimumDistance: 0))
            .onChanged { value in
                guard !locked else { return }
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

    private func seekEnded(_ editing: Bool) {
        scrubbing = editing
        if !editing {
            player?.seek(to: CMTime(seconds: current, preferredTimescale: 600))
            ended = false
        }
        showControls = true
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
        let item = AVPlayerItem(asset: asset)
        let next = AVPlayer(playerItem: item)
        next.actionAtItemEnd = .pause
        next.volume = volume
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

    private func teardown() {
        if let timeObserver, let player {
            player.removeTimeObserver(timeObserver)
        }
        if let endObserver {
            NotificationCenter.default.removeObserver(endObserver)
        }
        statusObserver?.invalidate()
        player?.pause()
        player = nil
        mediaProxy?.stop()
        mediaProxy = nil
        timeObserver = nil
        endObserver = nil
        statusObserver = nil
        playing = false
        ready = false
        applyInterfaceOrientation(landscape: restoreLandscape)
        if let savedBrightness {
            UIScreen.main.brightness = savedBrightness
        }
    }

    private func applyInterfaceOrientation(landscape: Bool) {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else { return }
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
