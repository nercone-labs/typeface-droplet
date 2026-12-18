package dev.nercone.typefacedroplet.boot

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.work.ExistingWorkPolicy
import androidx.work.ListenableWorker
import androidx.work.OneTimeWorkRequest
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager

/**
 * After a boot, has the engine check that the configuration is applied, and apply it if not
 * (`ApplyWorker`): mounts do not survive a reboot, and the boot hook may be missing or covered by
 * another module. The engine decides whether anything is to be applied, from what it keeps. After
 * an update of this application, has the engine brought up to date (`HookWorker`).
 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            Intent.ACTION_BOOT_COMPLETED -> enqueue(context, ApplyWorker.NAME, ApplyWorker::class.java)
            Intent.ACTION_MY_PACKAGE_REPLACED -> enqueue(context, HookWorker.NAME, HookWorker::class.java)
        }
    }

    fun enqueue(context: Context, name: String, worker: Class<out ListenableWorker>) {
        val request = OneTimeWorkRequest.Builder(worker)
            .setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
            .build()
        WorkManager.getInstance(context).enqueueUniqueWork(name, ExistingWorkPolicy.REPLACE, request)
    }
}
