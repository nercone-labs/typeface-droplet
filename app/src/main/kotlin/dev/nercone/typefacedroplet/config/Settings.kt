package dev.nercone.typefacedroplet.config

import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit
import dev.nercone.typefacedroplet.privilege.PrivilegeChoice
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * Preferences of the application itself: how it reaches the engine and what it asked the user.
 * Everything else (the configuration, the library, the choices about boots) the engine keeps in
 * its store. There is one instance per process (`Droplet.settings`), so that no part works on a
 * copy that misses the writes of another.
 */
class Settings(context: Context) {
    val preferences: SharedPreferences = context.getSharedPreferences(NAME, Context.MODE_PRIVATE)
    private val state = MutableStateFlow(read())
    val values: StateFlow<Values> = state

    /** The preferences, as one immutable value. */
    data class Values(
        val privilege: PrivilegeChoice = PrivilegeChoice.AUTOMATIC,
        /**
         * Whether the user declined a permission the application asked for on its own. It is then
         * asked for only when the user chooses to grant it, until the privilege choice changes.
         */
        val permissionDeclined: Boolean = false,
        /** Whether the notification permission was asked for, which happens once. */
        val notificationsAsked: Boolean = false,
    )

    fun read(): Values = Values(
        privilege = preferences.getString(PRIVILEGE, null)?.let { runCatching { PrivilegeChoice.valueOf(it) }.getOrNull() } ?: PrivilegeChoice.AUTOMATIC,
        permissionDeclined = preferences.getBoolean(PERMISSION_DECLINED, false),
        notificationsAsked = preferences.getBoolean(NOTIFICATIONS_ASKED, false),
    )

    /**
     * Replaces the values with `transform` of the current ones. Updates come from the main thread
     * and from workers, so they are serialized: two concurrent updates must not both start from
     * the same values and lose one of the changes.
     */
    @Synchronized
    fun update(transform: (Values) -> Values) {
        val next = transform(state.value)
        preferences.edit {
            putString(PRIVILEGE, next.privilege.name)
            putBoolean(PERMISSION_DECLINED, next.permissionDeclined)
            putBoolean(NOTIFICATIONS_ASKED, next.notificationsAsked)
        }
        state.value = next
    }

    companion object {
        const val NAME = "settings"
        const val PRIVILEGE = "privilege"
        const val PERMISSION_DECLINED = "permissionDeclined"
        const val NOTIFICATIONS_ASKED = "notificationsAsked"
    }
}
