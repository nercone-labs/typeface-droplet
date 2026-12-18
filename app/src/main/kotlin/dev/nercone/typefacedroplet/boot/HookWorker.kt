package dev.nercone.typefacedroplet.boot

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import dev.nercone.typefacedroplet.DropletApplication
import kotlinx.coroutines.CancellationException

/**
 * Brings the engine up to date after an update of the application (`Droplet.updated`): the files
 * of an earlier version that kept them itself are taken over, and an installed boot hook gets the
 * engine of this version. Nothing is applied or restarted. A failure (Shizuku has not started
 * yet after the update, say) is retried a few times with a backoff, and not notified: nothing is
 * worse than before the update, as the hook of the earlier version keeps working, and the next
 * start of the application does the same.
 */
class HookWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result {
        val droplet = (applicationContext as DropletApplication).droplet
        return try {
            droplet.awaitPrivilege()
            droplet.updated()
            Result.success()
        } catch (error: CancellationException) {
            throw error
        } catch (_: Exception) {
            if (runAttemptCount < MAX_RETRIES) Result.retry() else Result.failure()
        }
    }

    companion object {
        const val NAME = "hook-after-update"
        const val MAX_RETRIES = 3
    }
}
