package org.dishus.app.data

import android.content.Context
import uniffi.dishus_core.StreamQuality
import uniffi.dishus_core.StreamSettings

/** Non-secret preferences. Secrets live only in the vault. */
class Prefs(context: Context) {
    private val sp = context.getSharedPreferences("dishus", Context.MODE_PRIVATE)
    private val res = context.resources

    companion object {
        /** Resolution "Phone", the default: the shorter side of this phone's screen. */
        const val PHONE_HEIGHT = 0xFFFF
    }

    var lastPcId: String?
        get() = sp.getString("last_pc", null)
        set(v) = sp.edit().putString("last_pc", v).apply()

    /** Last SSH target, so the form comes back filled. The password is never stored. */
    var sshTarget: Triple<String, String, String>
        get() = Triple(sp.getString("ssh_host", "")!!, sp.getString("ssh_user", "")!!, sp.getString("ssh_port", "22")!!)
        set(v) = sp.edit().putString("ssh_host", v.first).putString("ssh_user", v.second).putString("ssh_port", v.third).apply()

    /** PC id the SSH screen last used through DiShus; "" = a typed address. */
    var sshPc: String
        get() = sp.getString("ssh_pc", "")!!
        set(v) = sp.edit().putString("ssh_pc", v).apply()

    var autoConnect: Boolean
        get() = sp.getBoolean("auto_connect", true)
        set(v) = sp.edit().putBoolean("auto_connect", v).apply()

    /** 0 = lock immediately when the app leaves the foreground. */
    var autoLockMinutes: Int
        get() = sp.getInt("auto_lock_min", 5)
        set(v) = sp.edit().putInt("auto_lock_min", v.coerceIn(0, 60)).apply()

    /**
     * Off by default (FLAG_SECURE: no screenshots, screen recording or recents thumbnail of the
     * PC screen). The user may allow it, e.g. to screenshot the PC for someone. The lock screen
     * stays protected regardless.
     */
    var allowScreenshots: Boolean
        get() = sp.getBoolean("allow_screenshots", false)
        set(v) = sp.edit().putBoolean("allow_screenshots", v).apply()

    /** The file-send warning was shown and accepted once. */
    var filesWarned: Boolean
        get() = sp.getBoolean("files_warned", false)
        set(v) = sp.edit().putBoolean("files_warned", v).apply()

    /** Look for a new release on GitHub at most once a day (on by default). */
    var updateCheck: Boolean
        get() = sp.getBoolean("update_check", true)
        set(v) = sp.edit().putBoolean("update_check", v).apply()

    /** Also offer pre-releases. */
    var betaUpdates: Boolean
        get() = sp.getBoolean("beta_updates", false)
        set(v) = sp.edit().putBoolean("beta_updates", v).apply()

    /** When GitHub was last asked (ms since 1970), successful or not. */
    var lastUpdateCheck: Long
        get() = sp.getLong("last_update_check", 0L)
        set(v) = sp.edit().putLong("last_update_check", v).apply()

    var haptics: Boolean
        get() = sp.getBoolean("haptics", true)
        set(v) = sp.edit().putBoolean("haptics", v).apply()

    var pointerSpeed: Float
        get() = sp.getFloat("pointer_speed", 1.6f)
        set(v) = sp.edit().putFloat("pointer_speed", v.coerceIn(0.3f, 5f)).apply()

    /** PC audio: off until the user turns it on once; remembered after that. */
    var audioOn: Boolean
        get() = sp.getBoolean("audio_on", false)
        set(v) = sp.edit().putBoolean("audio_on", v).apply()

    var audioVolume: Float
        get() = sp.getFloat("audio_volume", 1f)
        set(v) = sp.edit().putFloat("audio_volume", v.coerceIn(0f, 1f)).apply()

    var relays: List<String>
        get() = sp.getString("relays", "")!!.split('\n').map { it.trim() }.filter { it.isNotEmpty() }
        set(v) = sp.edit().putString("relays", v.joinToString("\n")).apply()

    var disableRelays: Boolean
        get() = sp.getBoolean("disable_relays", false)
        set(v) = sp.edit().putBoolean("disable_relays", v).apply()

    var stream: StreamSettings
        get() = StreamSettings(
            monitor = sp.getInt("monitor", 0).toUByte(),
            fps = sp.getInt("fps", 0).toUByte(),
            quality = runCatching { StreamQuality.valueOf(sp.getString("quality", "AUTO")!!) }
                .getOrDefault(StreamQuality.AUTO),
            maxHeight = sp.getInt("max_height", PHONE_HEIGHT).toUShort(),
        )
        set(v) = sp.edit()
            .putInt("monitor", v.monitor.toInt())
            .putInt("fps", v.fps.toInt())
            .putString("quality", v.quality.name)
            .putInt("max_height", v.maxHeight.toInt())
            .apply()

    /** The monitor last watched on each PC (the old shared setting before the first switch). */
    fun monitorFor(pcId: String): Int = sp.getInt("monitor_$pcId", sp.getInt("monitor", 0))
    fun setMonitorFor(pcId: String, monitor: Int) = sp.edit().putInt("monitor_$pcId", monitor).apply()

    /** [s] as sent to the PC: "Phone" becomes the screen's shorter side in pixels, read now so it
     *  follows a foldable being opened or closed. The PC never scales up. */
    fun toSend(s: StreamSettings): StreamSettings {
        if (s.maxHeight.toInt() != PHONE_HEIGHT) return s
        val h = res.displayMetrics.let { minOf(it.widthPixels, it.heightPixels) }
        return s.copy(maxHeight = h.coerceIn(240, 4320).toUShort())
    }
}
