package dev.nercone.typefacedroplet.boot

import android.Manifest
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import dev.nercone.typefacedroplet.DropletApplication
import dev.nercone.typefacedroplet.R
import dev.nercone.typefacedroplet.engine.AfterBootReport
import dev.nercone.typefacedroplet.engine.ReloadOutcome
import dev.nercone.typefacedroplet.ui.MainActivity
import kotlinx.coroutines.CancellationException

/**
 * Has the engine apply the configuration applied last after a boot when the boot hook did not
 * (no root manager runs boot scripts, or the hook is disabled); the engine finds whether it is
 * applied, and whether the user wants it (`typeface-droplet after-boot`). Shizuku may start after
 * this application, so it may be waited for first (`Droplet.awaitPrivilege`). The user is notified
 * when the configuration cannot be applied, including when the engine refuses because its guard
 * tripped during the previous boot.
 */
class ApplyWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result {
        val droplet = (applicationContext as DropletApplication).droplet
        return try {
            droplet.awaitPrivilege()
            // It runs after every boot, also where TypeFace Droplet was never set up: without a
            // privilege, the engine cannot tell whether anything is to be applied, and the user is
            // not told about something they may never have asked for. Where a root manager runs
            // the boot hook, its service applies the configuration in any case.
            if (droplet.selectPrivilege().privilege == null) return Result.success()
            val outcome = droplet.applyAfterBoot().value
            if ((outcome as? AfterBootReport.Applied)?.report?.reload == ReloadOutcome.IGNORED) notify(applicationContext.getString(R.string.boot_not_reloaded))
            Result.success()
        } catch (error: CancellationException) {
            // The work was stopped (replaced by the work of a later boot, or by the system): that
            // is no failure to report.
            throw error
        } catch (error: Exception) {
            notify(applicationContext.getString(R.string.boot_failed, error.message ?: error.toString()))
            Result.failure()
        }
    }

    fun notify(text: String) {
        if (applicationContext.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        val intent = PendingIntent.getActivity(applicationContext, 0, Intent(applicationContext, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val notification = NotificationCompat.Builder(applicationContext, DropletApplication.CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(applicationContext.getString(R.string.app_name))
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setContentIntent(intent)
            .setAutoCancel(true)
            .build()
        NotificationManagerCompat.from(applicationContext).notify(NOTIFICATION_ID, notification)
    }

    companion object {
        const val NAME = "apply-after-boot"
        const val NOTIFICATION_ID = 1
    }
}
