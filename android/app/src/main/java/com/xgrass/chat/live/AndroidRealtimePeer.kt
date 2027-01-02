package com.xgrass.chat.live

import android.content.Context
import org.webrtc.DataChannel
import org.webrtc.IceCandidate
import org.webrtc.MediaConstraints
import org.webrtc.MediaStream
import org.webrtc.PeerConnection
import org.webrtc.PeerConnectionFactory
import org.webrtc.RtpReceiver
import org.webrtc.SdpObserver
import org.webrtc.SessionDescription
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Device WebRTC peer used by OpenAI Realtime and the self-hosted gateway.
 * JVM tests never construct this class; they inject [FakeRealtimePeer].
 */
class AndroidRealtimePeer private constructor(
    private val factory: PeerConnectionFactory,
) : RealtimePeer {
    override var listener: RealtimePeerListener? = null
    private var connection: PeerConnection? = null
    private var channel: DataChannel? = null
    private val opened = AtomicBoolean(false)

    override fun createOffer(): String {
        val rtcConfig = PeerConnection.RTCConfiguration(
            listOf(PeerConnection.IceServer.builder("stun:stun.l.google.com:19302").createIceServer()),
        )
        val observer = object : PeerConnection.Observer {
            override fun onSignalingChange(state: PeerConnection.SignalingState?) {}
            override fun onIceConnectionChange(state: PeerConnection.IceConnectionState?) {
                if (state == PeerConnection.IceConnectionState.FAILED ||
                    state == PeerConnection.IceConnectionState.DISCONNECTED ||
                    state == PeerConnection.IceConnectionState.CLOSED
                ) {
                    listener?.onClosed(state.name)
                }
            }
            override fun onIceConnectionReceivingChange(receiving: Boolean) {}
            override fun onIceGatheringChange(state: PeerConnection.IceGatheringState?) {
                if (state == PeerConnection.IceGatheringState.COMPLETE) listener?.onIceComplete()
            }
            override fun onIceCandidate(candidate: IceCandidate?) {}
            override fun onIceCandidatesRemoved(candidates: Array<out IceCandidate>?) {}
            override fun onAddStream(stream: MediaStream?) {}
            override fun onRemoveStream(stream: MediaStream?) {}
            override fun onDataChannel(dc: DataChannel?) {
                if (dc != null) attachChannel(dc)
            }
            override fun onRenegotiationNeeded() {}
            override fun onAddTrack(receiver: RtpReceiver?, streams: Array<out MediaStream>?) {}
        }
        val pc = factory.createPeerConnection(rtcConfig, observer) ?: return ""
        connection = pc
        pc.addTrack(factory.createAudioTrack("audio0", factory.createAudioSource(MediaConstraints())), listOf("audio"))
        val init = DataChannel.Init().apply { ordered = true }
        attachChannel(pc.createDataChannel(LiveProof.DATA_CHANNEL, init))
        val latch = CountDownLatch(1)
        val sdp = arrayOfNulls<String>(1)
        pc.createOffer(object : SdpObserver {
            override fun onCreateSuccess(desc: SessionDescription?) {
                if (desc == null) {
                    latch.countDown()
                    return
                }
                pc.setLocalDescription(object : SdpObserver {
                    override fun onCreateSuccess(p0: SessionDescription?) {}
                    override fun onSetSuccess() {
                        sdp[0] = desc.description
                        latch.countDown()
                    }
                    override fun onCreateFailure(p0: String?) { latch.countDown() }
                    override fun onSetFailure(p0: String?) { latch.countDown() }
                }, desc)
            }
            override fun onSetSuccess() {}
            override fun onCreateFailure(error: String?) { latch.countDown() }
            override fun onSetFailure(error: String?) {}
        }, MediaConstraints())
        latch.await(8, TimeUnit.SECONDS)
        return sdp[0].orEmpty()
    }

    override fun setRemoteAnswer(sdp: String) {
        val pc = connection ?: return
        val desc = SessionDescription(SessionDescription.Type.ANSWER, sdp)
        pc.setRemoteDescription(object : SdpObserver {
            override fun onCreateSuccess(p0: SessionDescription?) {}
            override fun onSetSuccess() {}
            override fun onCreateFailure(p0: String?) {}
            override fun onSetFailure(p0: String?) {}
        }, desc)
    }

    override fun sendData(json: String) {
        val dc = channel ?: return
        val buffer = DataChannel.Buffer(ByteBuffer.wrap(json.toByteArray(StandardCharsets.UTF_8)), false)
        dc.send(buffer)
    }

    override fun close() {
        runCatching { channel?.close() }
        runCatching { connection?.close() }
        channel = null
        connection = null
        listener?.onClosed("closed")
    }

    private fun attachChannel(dc: DataChannel) {
        channel = dc
        dc.registerObserver(object : DataChannel.Observer {
            override fun onBufferedAmountChange(amount: Long) {}
            override fun onStateChange() {
                if (dc.state() == DataChannel.State.OPEN && opened.compareAndSet(false, true)) {
                    listener?.onDataChannelOpen()
                }
            }
            override fun onMessage(buffer: DataChannel.Buffer?) {
                if (buffer == null || buffer.binary) return
                val bytes = ByteArray(buffer.data.remaining())
                buffer.data.get(bytes)
                listener?.onEvent(String(bytes, StandardCharsets.UTF_8))
            }
        })
        if (dc.state() == DataChannel.State.OPEN && opened.compareAndSet(false, true)) {
            listener?.onDataChannelOpen()
        }
    }

    companion object {
        @Volatile private var initialized = false

        fun create(context: Context): RealtimePeer =
            runCatching {
                synchronized(this) {
                    if (!initialized) {
                        PeerConnectionFactory.initialize(
                            PeerConnectionFactory.InitializationOptions.builder(context.applicationContext)
                                .createInitializationOptions(),
                        )
                        initialized = true
                    }
                }
                val factory = PeerConnectionFactory.builder().createPeerConnectionFactory()
                AndroidRealtimePeer(factory)
            }.getOrDefault(FakeRealtimePeer())
    }
}
