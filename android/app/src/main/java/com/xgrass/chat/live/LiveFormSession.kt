package com.xgrass.chat.live

data class LiveFieldState(
    val key: String,
    val label: String,
    val intended: String? = null,
    val written: String? = null,
    val observed: String? = null,
    val version: Int = 0,
    val userCorrected: Boolean = false,
) {
    val verified: Boolean get() = intended != null && observed == intended
    val missing: Boolean get() = intended != null && observed.isNullOrBlank()
}

data class LiveReview(
    val verified: List<String>,
    val missing: List<String>,
    val unverifiable: List<String>,
    val writesLocked: Boolean,
)

/**
 * In-memory form ledger. Intended values come only from explicit user speech;
 * observed values come from the phone window. The session never submits.
 */
class LiveFormSession {
    private val lock = Any()
    private val fields = LinkedHashMap<String, LiveFieldState>()
    private val fingerprints = ArrayList<String>()
    private var writesLocked = false
    private var summary: String? = null

    fun recordIntent(label: String, value: String) {
        synchronized(lock) {
            val key = LiveFormPolicy.normalizeLabel(label)
            val current = fields[key]
            if (current?.userCorrected == true && current.observed == value) return
            fields[key] = (current ?: LiveFieldState(key, label)).copy(
                intended = value,
                version = (current?.version ?: 0) + 1,
            )
        }
    }

    fun recordWrite(label: String, value: String) {
        synchronized(lock) {
            if (writesLocked) return
            val key = LiveFormPolicy.normalizeLabel(label)
            val current = fields[key] ?: LiveFieldState(key, label)
            fields[key] = current.copy(written = value, version = current.version + 1)
        }
    }

    fun recordObserved(label: String, value: String, userEdited: Boolean = false) {
        synchronized(lock) {
            val key = LiveFormPolicy.normalizeLabel(label)
            val current = fields[key] ?: LiveFieldState(key, label)
            fields[key] = current.copy(
                observed = value,
                userCorrected = current.userCorrected || userEdited,
            )
        }
    }

    fun noteFingerprint(fingerprint: String) {
        synchronized(lock) {
            fingerprints += fingerprint
            if (fingerprints.size > 16) fingerprints.removeAt(0)
        }
    }

    fun looping(): Boolean = synchronized(lock) { LiveFormPolicy.isNoProgressLoop(fingerprints) }

    fun lockWrites() {
        synchronized(lock) { writesLocked = true }
    }

    fun writesLocked(): Boolean = synchronized(lock) { writesLocked }

    fun finish(summary: String): LiveReview {
        synchronized(lock) {
            writesLocked = true
            this.summary = summary
            val verified = fields.values.filter { it.verified }.map { it.label }
            val missing = fields.values.filter { it.missing }.map { it.label }
            val unverifiable = fields.values.filter {
                it.intended != null && !it.verified && !it.missing
            }.map { it.label }
            return LiveReview(verified, missing, unverifiable, writesLocked = true)
        }
    }

    fun snapshot(): List<LiveFieldState> = synchronized(lock) { fields.values.toList() }

    fun summary(): String? = synchronized(lock) { summary }

    fun shouldOverwrite(label: String): Boolean = synchronized(lock) {
        val current = fields[LiveFormPolicy.normalizeLabel(label)] ?: return true
        if (current.userCorrected) return false
        current.intended != null
    }
}
