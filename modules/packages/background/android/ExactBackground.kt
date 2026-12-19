package exact.modules.exact_background

import android.content.Context
import android.content.SharedPreferences
import androidx.work.Data
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequest
import androidx.work.Operation
import androidx.work.PeriodicWorkRequest
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import exact.runtime.CallContext
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.locks.ReentrantReadWriteLock
import kotlin.concurrent.read
import kotlin.concurrent.write

/**
 * WorkManager operations performed by the app-owned coordinator. Each waits until
 * WorkManager applies the change and throws on failure so durable metadata stays consistent.
 */
interface ExactWorkScheduler {
    fun enqueueUniquePeriodicWork(
        name: String,
        policy: ExistingPeriodicWorkPolicy,
        work: PeriodicWorkRequest,
    )

    fun enqueueUniqueOneTimeWork(
        name: String,
        policy: ExistingWorkPolicy,
        work: OneTimeWorkRequest,
    )

    fun cancelUniqueWork(name: String)
    fun cancelAllWorkByTag(tag: String)

    /**
     * Returns `true` if `workId` is currently unfinished under `name`, `false` if confirmed
     * absent/finished, or `null` if WorkManager lookup is unavailable.
     */
    fun isWorkInstalled(name: String, workId: String): Boolean? = null
}

/**
 * Waits for [operation] through thread interrupts so an interrupt cannot misreport an applied
 * WorkManager mutation as failed; restores the interrupt flag before returning.
 */
fun awaitResult(operation: Operation) {
    var interrupted = false
    try {
        while (true) {
            try {
                operation.result.get()
                return
            } catch (_: InterruptedException) {
                interrupted = true
            }
        }
    } finally {
        if (interrupted) Thread.currentThread().interrupt()
    }
}

/** [ExactWorkScheduler] backed by Android `WorkManager`. */
class ExactWorkManagerScheduler(private val context: Context) : ExactWorkScheduler {
    private fun workManager() = WorkManager.getInstance(context)

    override fun enqueueUniquePeriodicWork(
        name: String,
        policy: ExistingPeriodicWorkPolicy,
        work: PeriodicWorkRequest,
    ) {
        awaitResult(workManager().enqueueUniquePeriodicWork(name, policy, work))
    }

    override fun enqueueUniqueOneTimeWork(
        name: String,
        policy: ExistingWorkPolicy,
        work: OneTimeWorkRequest,
    ) {
        awaitResult(workManager().enqueueUniqueWork(name, policy, work))
    }

    override fun cancelUniqueWork(name: String) {
        awaitResult(workManager().cancelUniqueWork(name))
    }

    override fun cancelAllWorkByTag(tag: String) {
        awaitResult(workManager().cancelAllWorkByTag(tag))
    }

    override fun isWorkInstalled(name: String, workId: String): Boolean? =
        try {
            workManager().getWorkInfosForUniqueWork(name).get()
                .any { !it.state.isFinished && (it.id.toString() == workId || workId in it.tags) }
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
            null
        } catch (_: Throwable) {
            null
        }
}

/**
 * App-owned Android background scheduling coordinator (`LLP 1266.003`, zero global mutable
 * state per `P12`). Shared across every scene's [ExactBackgroundSession] and
 * [ExactOutboxWorkerFactory]:
 * - Tracks active in-process attempts for both periodic and one-shot wakes in memory (process
 *   death clears it by construction, preventing stale persisted active flags).
 * - Maintains durable schedule metadata, per-task registration tokens, per-account
 *   `accountPartitionEpoch` fences, epoch-tagged one-shot deadlines, and successor demand in
 *   [OWNERS_PREFS].
 */
class ExactBackgroundCoordinator(
    private val context: Context,
    private val scheduler: ExactWorkScheduler = ExactWorkManagerScheduler(context),
    private val declaredTasks: Map<String, ExactBackgroundTaskSpec> = emptyMap(),
    private val strictDeclarations: Boolean = declaredTasks.isNotEmpty(),
    private val clockMs: () -> Long = { System.currentTimeMillis() },
) {
    internal val owners: SharedPreferences =
        context.getSharedPreferences(ExactBackgroundSession.OWNERS_PREFS, Context.MODE_PRIVATE)

    internal data class ActiveAttempt(
        val attemptId: Long,
        val accountId: String,
        val accountEpoch: Long,
        val registrationToken: Long,
        val isOneShot: Boolean,
        val network: ExactBackgroundNetworkMode?,
        val charging: Boolean?,
        val workId: String = "",
        val revoked: AtomicBoolean = AtomicBoolean(false),
    )

    internal sealed class AttemptAdmission {
        data object Rejected : AttemptAdmission()
        data object Busy : AttemptAdmission()
        data object Settled : AttemptAdmission()
        data class Admitted(val attempt: ActiveAttempt) : AttemptAdmission()
    }

    internal enum class AttemptStatus { CURRENT, REVOKED, UNAVAILABLE }
    internal enum class AttemptCompletion { DRAINED, RETRY, FAILED, REVOKED }
    private data class PromotedSuccessor(
        val accountId: String,
        val accountEpoch: Long,
        val registrationToken: Long,
        val dueMs: Long,
        val network: ExactBackgroundNetworkMode,
        val charging: Boolean,
        val work: OneTimeWorkRequest,
    )
    private data class PendingCleanup(val token: Long, val workId: String)

    private val nextAttemptId = AtomicLong(0L)
    private val activeAttempts = HashMap<String, ActiveAttempt>()
    private val pendingRestores = LinkedHashMap<String, ExactBackgroundPriorSpec>()
    private val pendingOneShotCleanups = HashMap<String, PendingCleanup>()
    private val retryingOneShotTasks = HashSet<String>()
    private val inMemoryAccountEpochs = HashMap<String, Long>()
    private val failedSignOutAccounts = HashSet<String>()

    private fun accountKey(taskId: String): String = ExactBackgroundPrefs.accountKey(taskId)
    private fun specKey(taskId: String): String = ExactBackgroundPrefs.specKey(taskId)
    internal fun tokenKey(taskId: String): String = ExactBackgroundPrefs.tokenKey(taskId)
    internal fun pendingConfirmKey(taskId: String): String = ExactBackgroundPrefs.pendingConfirmKey(taskId)
    internal fun pendingPolicyKey(taskId: String): String = ExactBackgroundPrefs.pendingPolicyKey(taskId)
    internal fun periodicDueKey(taskId: String): String = ExactBackgroundPrefs.periodicDueKey(taskId)
    internal fun periodicWorkIdKey(taskId: String): String = ExactBackgroundPrefs.periodicWorkIdKey(taskId)
    internal fun oneShotDueKey(taskId: String): String = ExactBackgroundPrefs.oneShotDueKey(taskId)
    internal fun oneShotAccountKey(taskId: String): String = ExactBackgroundPrefs.oneShotAccountKey(taskId)
    internal fun oneShotEpochKey(taskId: String): String = ExactBackgroundPrefs.oneShotEpochKey(taskId)
    internal fun oneShotNetworkKey(taskId: String): String = ExactBackgroundPrefs.oneShotNetworkKey(taskId)
    internal fun oneShotChargingKey(taskId: String): String = ExactBackgroundPrefs.oneShotChargingKey(taskId)
    internal fun oneShotWorkIdKey(taskId: String): String = ExactBackgroundPrefs.oneShotWorkIdKey(taskId)
    internal fun pendingOneShotKey(taskId: String): String = ExactBackgroundPrefs.pendingOneShotKey(taskId)
    internal fun pendingTakeoverKey(taskId: String): String = ExactBackgroundPrefs.pendingTakeoverKey(taskId)
    internal fun pendingTakeoverWorkNameKey(taskId: String): String = ExactBackgroundPrefs.pendingTakeoverWorkNameKey(taskId)
    internal fun pendingTakeoverWorkIdKey(taskId: String): String = ExactBackgroundPrefs.pendingTakeoverWorkIdKey(taskId)
    internal fun priorTakeoverKey(taskId: String): String = ExactBackgroundPrefs.priorTakeoverKey(taskId)
    internal fun pendingCancelPeriodicKey(taskId: String): String = ExactBackgroundPrefs.pendingCancelPeriodicKey(taskId)
    internal fun retryingOneShotKey(taskId: String): String = ExactBackgroundPrefs.retryingOneShotKey(taskId)
    internal fun successorFlagKey(taskId: String): String = ExactBackgroundPrefs.successorFlagKey(taskId)
    internal fun successorAccountKey(taskId: String): String = ExactBackgroundPrefs.successorAccountKey(taskId)
    internal fun successorEpochKey(taskId: String): String = ExactBackgroundPrefs.successorEpochKey(taskId)
    internal fun successorDueKey(taskId: String): String = ExactBackgroundPrefs.successorDueKey(taskId)
    internal fun successorNetworkKey(taskId: String): String = ExactBackgroundPrefs.successorNetworkKey(taskId)
    internal fun successorChargingKey(taskId: String): String = ExactBackgroundPrefs.successorChargingKey(taskId)
    internal fun successorPredWorkIdKey(taskId: String): String = ExactBackgroundPrefs.successorPredWorkIdKey(taskId)

    private fun commitOrThrow(editor: SharedPreferences.Editor) =
        check(editor.commit()) { "background schedule state was not persisted" }

    private fun snapshotPriorLocked(taskId: String) = ExactBackgroundPrefs.snapshotPrior(owners, taskId)
    private fun putPrior(editor: SharedPreferences.Editor, taskId: String, prior: ExactBackgroundPriorSpec) =
        ExactBackgroundPrefs.putPrior(editor, taskId, prior)

    private fun restorePendingLocked() {
        if (pendingRestores.isEmpty()) return
        val editor = owners.edit()
        for ((taskId, prior) in pendingRestores) {
            putPrior(editor, taskId, prior)
        }
        check(editor.commit()) {
            "an earlier rollback of ${pendingRestores.keys} was not persisted"
        }
        pendingRestores.clear()
    }

    private fun tryRestorePendingForTaskLocked(taskId: String): Boolean {
        val prior = pendingRestores[taskId] ?: return true
        val editor = owners.edit()
        putPrior(editor, taskId, prior)
        if (!editor.commit()) return false
        pendingRestores.remove(taskId)
        return true
    }

    private fun flushPendingOneShotCleanupLocked(taskId: String): Boolean {
        val pending = pendingOneShotCleanups[taskId] ?: return true
        val currentToken = owners.getLong(tokenKey(taskId), -1L)
        val currentWorkId = owners.getString(oneShotWorkIdKey(taskId), null)
        val matchesCurrent = (pending.token == 0L || currentToken == pending.token) &&
            (pending.workId.isEmpty() || currentWorkId == null || currentWorkId == pending.workId)
        if (matchesCurrent) {
            val editor = owners.edit()
            removeOneShotKeys(editor, taskId)
            editor.remove(successorPredWorkIdKey(taskId))
            if (!editor.commit()) return false
        }
        pendingOneShotCleanups.remove(taskId)
        retryingOneShotTasks.remove(taskId)
        return true
    }

    private fun isRetryingOneShotLocked(taskId: String): Boolean {
        val hasRetryFlag = taskId in retryingOneShotTasks || owners.getBoolean(retryingOneShotKey(taskId), false)
        val predId = owners.getString(successorPredWorkIdKey(taskId), null)
        val curId = owners.getString(oneShotWorkIdKey(taskId), null)
        val checkId = predId ?: curId
        if (!hasRetryFlag && predId == null) return false
        if (activeAttempts[taskId]?.isOneShot == true) return hasRetryFlag
        if (owners.getBoolean(pendingOneShotKey(taskId), false)) return true
        if (checkId == null) return hasRetryFlag
        val installed = scheduler.isWorkInstalled(ExactBackgroundSession.uniqueOneShotWorkName(taskId), checkId)
        if (installed != false) return true
        val editor = owners.edit().remove(successorPredWorkIdKey(taskId))
        if (curId == null || curId == checkId) {
            removeOneShotKeys(editor, taskId)
        }
        if (!editor.commit()) return true
        retryingOneShotTasks.remove(taskId)
        pendingOneShotCleanups.remove(taskId)
        return false
    }

    private fun pruneTerminalOneShotRowLocked(taskId: String): Boolean {
        if (activeAttempts[taskId]?.isOneShot == true) return true
        val status = ExactBackgroundPrefs.pruneTerminalOneShotRow(owners, scheduler, taskId)
        if (status == -1) clearRetryAndCleanupStateLocked(taskId)
        return status != 0
    }

    private fun clearRetryAndCleanupStateLocked(taskId: String) {
        retryingOneShotTasks.remove(taskId)
        pendingOneShotCleanups.remove(taskId)
    }

    private fun tryFinishPendingPeriodicCancelLocked(taskId: String) {
        val obsoleteId = owners.getString(pendingCancelPeriodicKey(taskId), null) ?: return
        if (owners.getBoolean(pendingTakeoverKey(taskId), false)) return
        val hasPeriodic = owners.getString(accountKey(taskId), null) != null
        val pendingConfirm = owners.getBoolean(pendingConfirmKey(taskId), false)
        if (hasPeriodic && !pendingConfirm) {
            owners.edit().remove(pendingCancelPeriodicKey(taskId)).commit()
            return
        }
        if (hasPeriodic && (obsoleteId == "*" || obsoleteId == owners.getString(periodicWorkIdKey(taskId), null))) {
            return
        }
        if (obsoleteId != "*") {
            val stillThere = scheduler.isWorkInstalled(
                ExactBackgroundSession.uniquePeriodicWorkName(taskId),
                obsoleteId,
            ) ?: return
            if (!stillThere) {
                owners.edit().remove(pendingCancelPeriodicKey(taskId)).commit()
                return
            }
        }
        runCatching {
            scheduler.cancelUniqueWork(ExactBackgroundSession.uniquePeriodicWorkName(taskId))
            owners.edit().remove(pendingCancelPeriodicKey(taskId)).commit()
        }
    }

    /**
     * Resolves an interrupted takeover or replacement against WorkManager's authoritative
     * request inventory before any read, write, admission, or sign-out uses the row.
     * Returns `false` if WorkManager lookup or durable commit is temporarily unavailable.
     */
    private fun resolvePendingTakeoverLocked(taskId: String, admittingOneShotWorkId: String = ""): Boolean {
        if (!owners.getBoolean(pendingTakeoverKey(taskId), false)) return true
        val workName = owners.getString(pendingTakeoverWorkNameKey(taskId), null)
        val workId = owners.getString(pendingTakeoverWorkIdKey(taskId), null)
        val isOneShot = workName == ExactBackgroundSession.uniqueOneShotWorkName(taskId)
        val installed = if (isOneShot && workId != null && admittingOneShotWorkId.isNotEmpty() && admittingOneShotWorkId == workId) {
            true
        } else if (workName != null && workId != null) {
            scheduler.isWorkInstalled(workName, workId)
        } else {
            false
        } ?: return false
        val rawPrior = owners.getString(priorTakeoverKey(taskId), null)
        val priorA = rawPrior?.let { ExactBackgroundPriorCodec.decode(it) }
        if (installed) {
            val isPeriodic = workName == ExactBackgroundSession.uniquePeriodicWorkName(taskId)
            val newOwner = if (isPeriodic) {
                owners.getString(accountKey(taskId), null)
            } else {
                owners.getString(oneShotAccountKey(taskId), null)
            } ?: owners.getString(accountKey(taskId), null)
                ?: owners.getString(oneShotAccountKey(taskId), null)
            val crossAccount = priorA != null &&
                ((priorA.account != null && priorA.account != newOwner) ||
                    (priorA.oneShotAccount != null && priorA.oneShotAccount != newOwner) ||
                    (priorA.successorAccount != null && priorA.successorAccount != newOwner))
            val needsPeriodicCancel = isOneShot && priorA?.account != null && priorA.account != newOwner
            if (isOneShot || crossAccount) clearRetryAndCleanupStateLocked(taskId)
            val committed = ExactBackgroundPrefs.commitConfirmOrRollback(owners, pendingRestores, taskId) { editor ->
                if (isPeriodic) {
                    editor.remove(pendingConfirmKey(taskId))
                        .remove(pendingPolicyKey(taskId))
                        .remove(pendingCancelPeriodicKey(taskId))
                    if (workId != null) editor.putString(periodicWorkIdKey(taskId), workId)
                }
                if (isOneShot) {
                    editor.remove(pendingOneShotKey(taskId))
                    removeSuccessorKeys(editor, taskId)
                    if (workId != null) editor.putString(oneShotWorkIdKey(taskId), workId)
                }
                if (needsPeriodicCancel) {
                    val cancelTarget = if (priorA?.pendingConfirm == true) "*" else (priorA?.periodicWorkId ?: "*")
                    editor.putString(pendingCancelPeriodicKey(taskId), cancelTarget)
                }
                ExactBackgroundPrefs.removeTakeoverKeys(editor, taskId)
            }
            if (!committed) return false
            if (needsPeriodicCancel) {
                tryFinishPendingPeriodicCancelLocked(taskId)
            } else if (isPeriodic && priorA?.oneShotAccount != null && priorA.oneShotAccount != newOwner) {
                runCatching { scheduler.cancelUniqueWork(ExactBackgroundSession.uniqueOneShotWorkName(taskId)) }
            }
            return true
        }
        var clearLocalRetry = true
        val verified = if (priorA != null) {
            (ExactBackgroundPrefs.verifyRestoredPrior(priorA, taskId, scheduler) ?: return false).also {
                clearLocalRetry = it.oneShotAccount == null || !it.retryingOneShot
            }
        } else null
        val restored = ExactBackgroundPrefs.commitConfirmOrRollback(owners, pendingRestores, taskId) { restore ->
            if (verified != null) {
                putPrior(restore, taskId, verified)
            } else {
                removePeriodicKeys(restore, taskId)
                removeOneShotKeys(restore, taskId)
                removeSuccessorKeys(restore, taskId)
                ExactBackgroundPrefs.removeTakeoverKeys(restore, taskId)
            }
        }
        if (!restored) return false
        if (clearLocalRetry) clearRetryAndCleanupStateLocked(taskId)
        return true
    }

    private fun prunePendingRestoresForAccountLocked(accountId: String) {
        for (entry in pendingRestores.entries) {
            // Keep even an all-null pruned entry so restorePendingLocked() wipes any rejected takeover on disk.
            ExactBackgroundPrefs.prunePriorForAccount(entry.value, accountId)?.let { entry.setValue(it) }
        }
    }

    private fun currentOwnerLocked(taskId: String): String? =
        owners.getString(accountKey(taskId), null)
            ?: owners.getString(oneShotAccountKey(taskId), null)
            ?: owners.getString(successorAccountKey(taskId), null)

    private fun nextTokenLocked(taskId: String, preserveForAccount: String?): Long {
        val currentOwner = currentOwnerLocked(taskId)
        val existing = owners.getLong(tokenKey(taskId), 0L)
        return if (preserveForAccount != null && currentOwner == preserveForAccount && existing > 0L) {
            existing
        } else {
            existing + 1L
        }
    }

    private fun isOwnerAndTokenCurrentLocked(
        taskId: String,
        accountId: String,
        expectedEpoch: Long,
        expectedToken: Long,
        isOneShot: Boolean,
        workId: String = "",
    ): Boolean {
        if (!isEpochCurrentLocked(accountId, expectedEpoch)) return false
        if (expectedToken > 0L) {
            if (owners.getLong(tokenKey(taskId), -1L) != expectedToken) return false
        } else if (owners.contains(tokenKey(taskId))) {
            return false
        }
        val persistedOwner = if (isOneShot) {
            owners.getString(oneShotAccountKey(taskId), null)
        } else {
            owners.getString(accountKey(taskId), null)
        }
        if (persistedOwner != accountId) return false
        if (isOneShot && owners.contains(oneShotEpochKey(taskId))) {
            if (owners.getLong(oneShotEpochKey(taskId), -1L) != expectedEpoch) return false
        }
        if (isOneShot && workId.isNotEmpty()) {
            val expectedWorkId = owners.getString(oneShotWorkIdKey(taskId), null)
            if (expectedWorkId != null && workId != expectedWorkId) return false
        }
        return true
    }

    private fun isWorkerAuthorizedLocked(
        taskId: String,
        accountId: String,
        expectedEpoch: Long,
        expectedToken: Long,
        isOneShot: Boolean,
        expectedNetwork: ExactBackgroundNetworkMode?,
        expectedCharging: Boolean?,
        workId: String = "",
    ): Boolean {
        if (strictDeclarations) {
            val decl = declaredTasks[taskId] ?: return false
            if (expectedToken <= 0L) return false
            if (expectedNetwork == null || expectedNetwork != decl.network) return false
            if (expectedCharging == null || expectedCharging != decl.charging) return false
        }
        return isOwnerAndTokenCurrentLocked(
            taskId, accountId, expectedEpoch, expectedToken, isOneShot, workId,
        )
    }

    private fun retireUndeclaredTaskLocked(taskId: String) {
        val nextToken = owners.getLong(tokenKey(taskId), 0L) + 1L
        val editor = owners.edit()
            .putLong(tokenKey(taskId), nextToken)
            .putString(pendingCancelPeriodicKey(taskId), "*")
        removePeriodicKeys(editor, taskId)
        removeOneShotKeys(editor, taskId)
        removeSuccessorKeys(editor, taskId)
        ExactBackgroundPrefs.removeTakeoverKeys(editor, taskId)
        if (editor.commit()) pendingRestores.remove(taskId)
        clearRetryAndCleanupStateLocked(taskId)
        runCatching {
            scheduler.cancelUniqueWork(ExactBackgroundSession.uniquePeriodicWorkName(taskId))
            owners.edit().remove(pendingCancelPeriodicKey(taskId)).commit()
        }
        runCatching { scheduler.cancelUniqueWork(ExactBackgroundSession.uniqueOneShotWorkName(taskId)) }
    }

    private fun rebindUpgradedTaskLocked(
        taskId: String,
        accountId: String,
        epoch: Long,
        isOneShot: Boolean,
        decl: ExactBackgroundTaskSpec,
    ): Boolean = ExactBackgroundPrefs.rebindUpgradedTask(
        owners, scheduler, clockMs, pendingRestores, taskId, accountId, epoch, isOneShot, decl,
    )

    internal fun beginAttempt(
        taskId: String,
        accountId: String,
        expectedEpoch: Long,
        expectedToken: Long,
        isOneShot: Boolean,
        expectedNetwork: ExactBackgroundNetworkMode? = null,
        expectedCharging: Boolean? = null,
        expectedSpec: String? = null,
        workId: String = "",
    ): AttemptAdmission = synchronized(owners) {
        if (!tryRestorePendingForTaskLocked(taskId)) return AttemptAdmission.Busy
        val admittingId = if (isOneShot && workId.isNotEmpty() &&
            isOwnerAndTokenCurrentLocked(taskId, accountId, expectedEpoch, expectedToken, true, workId)
        ) workId else ""
        if (!resolvePendingTakeoverLocked(taskId, admittingId)) return AttemptAdmission.Busy
        val pendingCleanup = pendingOneShotCleanups[taskId]
        if (isOneShot && pendingCleanup != null) {
            val matchesDrained = pendingCleanup.token == expectedToken &&
                (pendingCleanup.workId.isEmpty() || workId.isEmpty() || pendingCleanup.workId == workId)
            if (matchesDrained) {
                if (!flushPendingOneShotCleanupLocked(taskId)) return AttemptAdmission.Busy
                runCatching { readPromotableSuccessorLocked(taskId)?.let { promoteSuccessorWorkLocked(taskId, it) } }
                return AttemptAdmission.Settled
            }
        }
        if (!isWorkerAuthorizedLocked(
                taskId, accountId, expectedEpoch, expectedToken, isOneShot,
                expectedNetwork, expectedCharging, workId,
            )
        ) {
            if (strictDeclarations) {
                val decl = declaredTasks[taskId]
                if (decl == null) {
                    retireUndeclaredTaskLocked(taskId)
                } else if (expectedToken > 0L &&
                    isOwnerAndTokenCurrentLocked(
                        taskId, accountId, expectedEpoch, expectedToken, isOneShot, workId,
                    ) &&
                    (expectedNetwork != decl.network || expectedCharging != decl.charging)
                ) {
                    val rebound = rebindUpgradedTaskLocked(taskId, accountId, expectedEpoch, isOneShot, decl)
                    if (isOneShot && !rebound) return AttemptAdmission.Busy
                }
            }
            return AttemptAdmission.Rejected
        }
        if (taskId in activeAttempts) {
            return AttemptAdmission.Busy
        }
        if (!isOneShot &&
            owners.getBoolean(pendingConfirmKey(taskId), false) &&
            expectedSpec != null &&
            expectedSpec == owners.getString(specKey(taskId), null)
        ) {
            if (!ExactBackgroundPrefs.confirmPendingPeriodic(owners, pendingRestores, taskId)) return AttemptAdmission.Busy
        } else if (isOneShot) {
            if (owners.getBoolean(pendingOneShotKey(taskId), false) &&
                !ExactBackgroundPrefs.confirmPendingOneShot(owners, pendingRestores, taskId)
            ) return AttemptAdmission.Busy
            val oneShotDue = if (owners.contains(oneShotDueKey(taskId))) {
                owners.getLong(oneShotDueKey(taskId), Long.MAX_VALUE)
            } else Long.MAX_VALUE
            val oneShotNet = expectedNetwork?.wire
                ?: (owners.getString(oneShotNetworkKey(taskId), "connected") ?: "connected")
            val oneShotChg = expectedCharging ?: owners.getBoolean(oneShotChargingKey(taskId), false)
            if (!ExactBackgroundPrefs.consumeCoveredSuccessor(
                    owners, pendingRestores, declaredTasks, taskId, accountId, expectedEpoch,
                    oneShotDue, oneShotNet, oneShotChg, clockMs(),
                )
            ) return AttemptAdmission.Busy
        }
        val attempt = ActiveAttempt(
            attemptId = nextAttemptId.incrementAndGet(),
            accountId = accountId,
            accountEpoch = expectedEpoch,
            registrationToken = expectedToken,
            isOneShot = isOneShot,
            network = expectedNetwork,
            charging = expectedCharging,
            workId = workId,
        )
        activeAttempts[taskId] = attempt
        AttemptAdmission.Admitted(attempt)
    }

    internal fun <T> admitClaim(taskId: String, attempt: ActiveAttempt, work: () -> T): T? =
        synchronized(owners) {
            if (!tryRestorePendingForTaskLocked(taskId)) return null
            if (!isAttemptCurrentLocked(taskId, attempt)) return null
            work()
        }

    internal fun checkAttemptStatus(taskId: String, attempt: ActiveAttempt): AttemptStatus =
        synchronized(owners) {
            if (attempt.revoked.get() || activeAttempts[taskId]?.attemptId != attempt.attemptId) {
                return AttemptStatus.REVOKED
            }
            if (!tryRestorePendingForTaskLocked(taskId)) return AttemptStatus.UNAVAILABLE
            if (isAttemptCurrentLocked(taskId, attempt)) AttemptStatus.CURRENT else AttemptStatus.REVOKED
        }

    internal fun isAttemptCurrent(taskId: String, attempt: ActiveAttempt): Boolean =
        checkAttemptStatus(taskId, attempt) == AttemptStatus.CURRENT

    private fun isAttemptCurrentLocked(taskId: String, attempt: ActiveAttempt): Boolean =
        !attempt.revoked.get() &&
            activeAttempts[taskId]?.attemptId == attempt.attemptId &&
            isWorkerAuthorizedLocked(
                taskId, attempt.accountId, attempt.accountEpoch, attempt.registrationToken,
                attempt.isOneShot, attempt.network, attempt.charging, attempt.workId,
            )

    internal fun markInFlight(taskId: String, accountId: String, epoch: Long): ActiveAttempt =
        synchronized(owners) {
            val token = owners.getLong(tokenKey(taskId), 0L)
            val attempt = ActiveAttempt(
                nextAttemptId.incrementAndGet(), accountId, epoch, token, true, null, null,
            )
            activeAttempts[taskId] = attempt
            attempt
        }

    internal fun finishAttempt(
        taskId: String,
        attempt: ActiveAttempt,
        completion: AttemptCompletion,
    ): Boolean = synchronized(owners) {
        if (activeAttempts[taskId]?.attemptId == attempt.attemptId) {
            activeAttempts.remove(taskId)
        }
        if (!tryRestorePendingForTaskLocked(taskId)) return false
        val terminalOneShot =
            attempt.isOneShot &&
                (completion == AttemptCompletion.DRAINED || completion == AttemptCompletion.FAILED)
        if (terminalOneShot) {
            val currentOneShotAccount = owners.getString(oneShotAccountKey(taskId), null)
            val currentToken = owners.getLong(tokenKey(taskId), -1L)
            val currentWorkId = owners.getString(oneShotWorkIdKey(taskId), null)
            if (attempt.workId.isNotEmpty() && currentWorkId != null && currentWorkId != attempt.workId) {
                return true
            }
            if (currentOneShotAccount == attempt.accountId &&
                (attempt.registrationToken == 0L || currentToken == attempt.registrationToken)
            ) {
                val editor = owners.edit()
                removeOneShotKeys(editor, taskId)
                editor.remove(successorPredWorkIdKey(taskId))
                if (!editor.commit()) {
                    pendingOneShotCleanups[taskId] = PendingCleanup(attempt.registrationToken, attempt.workId)
                    return false
                }
                pendingOneShotCleanups.remove(taskId)
                retryingOneShotTasks.remove(taskId)
            }
        }
        if (attempt.isOneShot && completion == AttemptCompletion.RETRY) {
            val stillCurrent = !attempt.revoked.get() &&
                isOwnerAndTokenCurrentLocked(
                    taskId, attempt.accountId, attempt.accountEpoch, attempt.registrationToken, true, attempt.workId,
                )
            if (stillCurrent) {
                retryingOneShotTasks.add(taskId)
                owners.edit().putBoolean(retryingOneShotKey(taskId), true).commit()
                pruneStaleSuccessorLocked(taskId)
            }
            return true
        }
        readPromotableSuccessorLocked(taskId)?.let { next ->
            promoteSuccessorWorkLocked(taskId, next)
        }
        true
    }

    internal fun clearInFlightAndPromoteSuccessor(
        taskId: String,
        accountId: String,
        epoch: Long,
        succeeded: Boolean,
    ) {
        val current = synchronized(owners) { activeAttempts[taskId] }
            ?.takeIf { it.accountId == accountId && it.accountEpoch == epoch }
            ?: ActiveAttempt(-1L, accountId, epoch, 0L, true, null, null)
        finishAttempt(
            taskId,
            current,
            if (succeeded) AttemptCompletion.DRAINED else AttemptCompletion.RETRY,
        )
    }

    /**
     * Reconciles durable successor demand, unconfirmed same-account one-shots, retired strict
     * declarations, and upgraded constraint mismatches left behind by prior failures or updates.
     */
    fun reconcilePendingSuccessors() {
        synchronized(owners) {
            for (taskId in pendingRestores.keys.toList()) {
                tryRestorePendingForTaskLocked(taskId)
            }
            val takeoverIds = owners.all.keys
                .filter { it.startsWith("pendingTakeover:") }
                .map { it.removePrefix("pendingTakeover:") }
                .sorted()
            for (taskId in takeoverIds) {
                if (taskId in activeAttempts || taskId in pendingRestores) continue
                runCatching { resolvePendingTakeoverLocked(taskId) }
            }
            val cancelPeriodicIds = owners.all.keys
                .filter { it.startsWith("pendingCancelPeriodic:") }
                .map { it.removePrefix("pendingCancelPeriodic:") }
                .sorted()
            for (taskId in cancelPeriodicIds) {
                tryFinishPendingPeriodicCancelLocked(taskId)
            }
            for (taskId in pendingOneShotCleanups.keys.toList()) {
                flushPendingOneShotCleanupLocked(taskId)
            }
            if (strictDeclarations) {
                reconcileStrictDeclarationsLocked()
            }
            val pendingOneShotIds = owners.all.keys
                .filter { it.startsWith("pendingOneShot:") }
                .map { it.removePrefix("pendingOneShot:") }
                .sorted()
            for (taskId in pendingOneShotIds) {
                if (taskId in activeAttempts || taskId in pendingRestores) continue
                if (owners.getBoolean(pendingTakeoverKey(taskId), false)) continue
                runCatching { reconcilePendingOneShotLocked(taskId) }
            }
            val successorIds = owners.all.keys
                .filter { it.startsWith("successor:") }
                .map { it.removePrefix("successor:") }
                .sorted()
            for (taskId in successorIds) {
                if (taskId in activeAttempts || taskId in pendingRestores || taskId in pendingOneShotCleanups) {
                    continue
                }
                if (owners.getBoolean(pendingTakeoverKey(taskId), false) || isRetryingOneShotLocked(taskId)) {
                    continue
                }
                runCatching {
                    readPromotableSuccessorLocked(taskId)?.let { next ->
                        promoteSuccessorWorkLocked(taskId, next)
                    }
                }
            }
        }
    }

    private fun reconcileStrictDeclarationsLocked() {
        val periodicPrefix = accountKey("")
        val oneShotPrefix = oneShotAccountKey("")
        val seenIds = LinkedHashSet<String>()
        for (key in owners.all.keys) {
            if (key.startsWith(periodicPrefix)) seenIds += key.removePrefix(periodicPrefix)
            if (key.startsWith(oneShotPrefix)) seenIds += key.removePrefix(oneShotPrefix)
        }
        for (taskId in seenIds.sorted()) {
            if (taskId in activeAttempts || taskId in pendingRestores) continue
            if (owners.getBoolean(pendingTakeoverKey(taskId), false)) continue
            val decl = declaredTasks[taskId]
            if (decl == null) {
                retireUndeclaredTaskLocked(taskId)
                continue
            }
            val periodicAccount = owners.getString(accountKey(taskId), null)
            val periodicSpec = owners.getString(specKey(taskId), null)
            if (periodicAccount != null && periodicSpec != null) {
                val parts = periodicSpec.split(":")
                val epoch = parts.getOrNull(0)?.toLongOrNull()
                if (epoch != null && isEpochCurrentLocked(periodicAccount, epoch) &&
                    (parts.getOrNull(2) != decl.network.wire ||
                        parts.getOrNull(3) != decl.charging.toString() ||
                        owners.getBoolean(pendingConfirmKey(taskId), false))
                ) {
                    rebindUpgradedTaskLocked(taskId, periodicAccount, epoch, isOneShot = false, decl = decl)
                    if (taskId in pendingRestores) continue
                }
            }
            val osAccount = owners.getString(oneShotAccountKey(taskId), null)
            val osEpoch = owners.getLong(oneShotEpochKey(taskId), -1L)
            if (osAccount != null &&
                !owners.getBoolean(pendingOneShotKey(taskId), false) &&
                isEpochCurrentLocked(osAccount, osEpoch)
            ) {
                val storedNet = owners.getString(oneShotNetworkKey(taskId), null)
                val storedChg = owners.getBoolean(oneShotChargingKey(taskId), false)
                if (storedNet != decl.network.wire || storedChg != decl.charging) {
                    if (!pruneTerminalOneShotRowLocked(taskId)) continue
                    if (owners.getString(oneShotAccountKey(taskId), null) == osAccount) {
                        rebindUpgradedTaskLocked(taskId, osAccount, osEpoch, isOneShot = true, decl = decl)
                    }
                }
            }
        }
    }

    private fun reconcilePendingOneShotLocked(taskId: String) {
        val accountId = owners.getString(oneShotAccountKey(taskId), null)
        val token = if (accountId != null) nextTokenLocked(taskId, preserveForAccount = accountId) else 1L
        ExactBackgroundPrefs.reconcilePendingOneShot(
            owners, scheduler, clockMs, pendingRestores, declaredTasks, strictDeclarations, taskId, token,
            ::isEpochCurrentLocked,
        )
    }

    private fun pruneStaleSuccessorLocked(taskId: String) {
        if (!owners.getBoolean(successorFlagKey(taskId), false)) return
        if (strictDeclarations && taskId !in declaredTasks) {
            clearSuccessorLocked(taskId)
            return
        }
        val succAccount = owners.getString(successorAccountKey(taskId), null)
        val succEpoch = owners.getLong(successorEpochKey(taskId), -1L)
        if (succAccount == null || !isEpochCurrentLocked(succAccount, succEpoch)) {
            clearSuccessorLocked(taskId)
        }
    }

    private fun readPromotableSuccessorLocked(taskId: String): PromotedSuccessor? {
        if (taskId in pendingOneShotCleanups ||
            isRetryingOneShotLocked(taskId) ||
            owners.getBoolean(pendingTakeoverKey(taskId), false)
        ) {
            return null
        }
        if (!owners.getBoolean(successorFlagKey(taskId), false)) return null
        if (strictDeclarations && taskId !in declaredTasks) {
            clearSuccessorLocked(taskId)
            return null
        }
        val succAccount = owners.getString(successorAccountKey(taskId), null)
        val succEpoch = owners.getLong(successorEpochKey(taskId), -1L)
        val succDue = owners.getLong(successorDueKey(taskId), 0L)
        val succNetWire = owners.getString(successorNetworkKey(taskId), "connected") ?: "connected"
        val declared = declaredTasks[taskId]
        val succNet = declared?.network
            ?: ExactBackgroundNetworkMode.values().firstOrNull { it.wire == succNetWire }
            ?: ExactBackgroundNetworkMode.CONNECTED
        val succCharging = declared?.charging
            ?: owners.getBoolean(successorChargingKey(taskId), false)
        if (succAccount == null || !isEpochCurrentLocked(succAccount, succEpoch)) {
            clearSuccessorLocked(taskId)
            return null
        }
        if (!pruneTerminalOneShotRowLocked(taskId)) return null
        val token = nextTokenLocked(taskId, preserveForAccount = succAccount)
        val existingAccount = owners.getString(oneShotAccountKey(taskId), null)
        val existingEpoch = if (owners.contains(oneShotEpochKey(taskId))) {
            owners.getLong(oneShotEpochKey(taskId), -1L)
        } else {
            succEpoch
        }
        val sameExistingOneShot = existingAccount == succAccount &&
            existingEpoch == succEpoch &&
            owners.contains(oneShotDueKey(taskId))
        val existingDue = if (sameExistingOneShot) owners.getLong(oneShotDueKey(taskId), succDue) else succDue
        if (sameExistingOneShot &&
            existingDue <= succDue &&
            !owners.getBoolean(pendingOneShotKey(taskId), false) &&
            owners.getString(oneShotNetworkKey(taskId), null) == succNet.wire &&
            owners.getBoolean(oneShotChargingKey(taskId), false) == succCharging &&
            owners.getString(oneShotWorkIdKey(taskId), null) != null
        ) {
            ExactBackgroundPrefs.consumeCoveredSuccessor(
                owners, pendingRestores, declaredTasks, taskId, succAccount, succEpoch,
                existingDue, succNet.wire, succCharging,
            )
            return null
        }
        val effectiveDue = if (sameExistingOneShot) minOf(existingDue, succDue) else succDue
        val delayMs = (effectiveDue - clockMs()).coerceAtLeast(0L)
        val work = ExactOutboxWakeWorker.buildOneShotWork(
            taskId = taskId,
            accountId = succAccount,
            accountEpoch = succEpoch,
            registrationToken = token,
            minDelayMs = delayMs,
            network = succNet,
            charging = succCharging,
        )
        return PromotedSuccessor(succAccount, succEpoch, token, effectiveDue, succNet, succCharging, work)
    }

    private fun promoteSuccessorWorkLocked(taskId: String, next: PromotedSuccessor) {
        val prior = snapshotPriorLocked(taskId)
        val edit = owners.edit()
            .putString(oneShotAccountKey(taskId), next.accountId)
            .putLong(oneShotEpochKey(taskId), next.accountEpoch)
            .putLong(oneShotDueKey(taskId), next.dueMs)
            .putString(oneShotNetworkKey(taskId), next.network.wire)
            .putBoolean(oneShotChargingKey(taskId), next.charging)
            .putString(oneShotWorkIdKey(taskId), next.work.id.toString())
            .putBoolean(pendingOneShotKey(taskId), true)
            .putBoolean(pendingTakeoverKey(taskId), true)
            .putString(pendingTakeoverWorkNameKey(taskId), ExactBackgroundSession.uniqueOneShotWorkName(taskId))
            .putString(pendingTakeoverWorkIdKey(taskId), next.work.id.toString())
            .putString(priorTakeoverKey(taskId), ExactBackgroundPriorCodec.encode(prior))
            .putLong(tokenKey(taskId), next.registrationToken)
            .remove(retryingOneShotKey(taskId))
        if (!edit.commit()) {
            pendingRestores[taskId] = prior
            throw IllegalStateException("background schedule state was not persisted")
        }
        try {
            scheduler.enqueueUniqueOneTimeWork(
                ExactBackgroundSession.uniqueOneShotWorkName(taskId),
                ExistingWorkPolicy.REPLACE,
                next.work,
            )
        } catch (failure: Throwable) {
            val restoreSucc = owners.edit()
            putPrior(restoreSucc, taskId, prior)
            if (!restoreSucc.commit()) {
                pendingRestores[taskId] = prior
            }
            throw failure
        }
        ExactBackgroundPrefs.commitConfirmOrRollback(owners, pendingRestores, taskId) { confirm ->
            confirm.remove(pendingOneShotKey(taskId))
            ExactBackgroundPrefs.removeTakeoverKeys(confirm, taskId)
            removeSuccessorKeys(confirm, taskId)
        }
    }

    private fun removePeriodicKeys(editor: SharedPreferences.Editor, taskId: String) =
        ExactBackgroundPrefs.removePeriodicKeys(editor, taskId)

    private fun removeOneShotKeys(editor: SharedPreferences.Editor, taskId: String) =
        ExactBackgroundPrefs.removeOneShotKeys(editor, taskId)

    private fun removeSuccessorKeys(editor: SharedPreferences.Editor, taskId: String) =
        ExactBackgroundPrefs.removeSuccessorKeys(editor, taskId)

    private fun clearSuccessorLocked(taskId: String) {
        owners.edit().also { removeSuccessorKeys(it, taskId) }.commit()
    }

    internal fun isEpochCurrent(accountId: String, expectedEpoch: Long): Boolean =
        synchronized(owners) { isEpochCurrentLocked(accountId, expectedEpoch) }

    private fun isEpochCurrentLocked(accountId: String, expectedEpoch: Long): Boolean {
        if (accountId in failedSignOutAccounts) return false
        val persisted = owners.getLong(ExactOutboxWakeWorker.epochKey(accountId), 0L)
        return maxOf(persisted, inMemoryAccountEpochs[accountId] ?: 0L) == expectedEpoch
    }

    private fun syncAccountEpochBeforeWriteLocked(accountId: String): Long {
        val epochKey = ExactOutboxWakeWorker.epochKey(accountId)
        val persisted = owners.getLong(epochKey, 0L)
        val mem = inMemoryAccountEpochs[accountId] ?: 0L
        if (accountId in failedSignOutAccounts || persisted < mem) {
            val target = maxOf(persisted + 1L, mem)
            commitOrThrow(owners.edit().putLong(epochKey, target))
            inMemoryAccountEpochs[accountId] = target
            failedSignOutAccounts.remove(accountId)
            return target
        }
        inMemoryAccountEpochs[accountId] = persisted
        return persisted
    }

    fun queryAvailability(): BackgroundAvailability = BackgroundAvailability(
        supported = true,
        lifetime = BackgroundLifetime.SYSTEM_RELAUNCH,
        minRecurringIntervalMs = PeriodicWorkRequest.MIN_PERIODIC_INTERVAL_MILLIS,
        reason = null,
    )

    private fun resolveSpec(
        taskId: String,
        fallbackNetwork: ExactBackgroundNetworkMode,
        fallbackCharging: Boolean,
    ): ExactBackgroundTaskSpec {
        declaredTasks[taskId]?.let { return it }
        require(!strictDeclarations) { "UNKNOWN_TASK: undeclared taskId $taskId" }
        return ExactBackgroundTaskSpec(taskId, fallbackNetwork, fallbackCharging)
    }

    fun requestSync(request: ExactBackgroundOneShotRequest) {
        require(request.taskId.isNotBlank() && request.taskId.toByteArray(Charsets.UTF_8).size <= 128) {
            "taskId must be 1..=128 non-blank UTF-8 bytes"
        }
        require(request.accountId.isNotBlank()) { "accountId must be non-blank" }
        require(request.minDelayMs in 0L..ExactBackgroundSession.MAX_SYNC_DURATION_MS) {
            "minDelayMs (${request.minDelayMs}) outside 0..${ExactBackgroundSession.MAX_SYNC_DURATION_MS}"
        }
        val spec = resolveSpec(request.taskId, request.network, request.charging)
        val now = clockMs()
        val desiredDue = saturatingAdd(now, request.minDelayMs)

        synchronized(owners) {
            restorePendingLocked()
            check(resolvePendingTakeoverLocked(request.taskId)) {
                "pending takeover resolution unavailable for ${request.taskId}"
            }
            check(flushPendingOneShotCleanupLocked(request.taskId)) {
                "background schedule state was not persisted"
            }
            val epoch = syncAccountEpochBeforeWriteLocked(request.accountId)
            val active = activeAttempts[request.taskId]
            val sameActive = active != null &&
                !active.revoked.get() &&
                active.accountId == request.accountId &&
                active.accountEpoch == epoch
            val sameRetrying = isRetryingOneShotLocked(request.taskId) &&
                owners.getString(oneShotAccountKey(request.taskId), null) == request.accountId &&
                owners.getLong(oneShotEpochKey(request.taskId), -1L) == epoch
            if (sameActive || sameRetrying) {
                val priorSucc = snapshotPriorLocked(request.taskId)
                val prevDue = if (owners.getBoolean(successorFlagKey(request.taskId), false) &&
                    owners.getString(successorAccountKey(request.taskId), null) == request.accountId &&
                    owners.getLong(successorEpochKey(request.taskId), -1L) == epoch
                ) {
                    owners.getLong(successorDueKey(request.taskId), desiredDue)
                } else {
                    desiredDue
                }
                val predWorkId = if (sameRetrying || active?.isOneShot == true) {
                    owners.getString(successorPredWorkIdKey(request.taskId), null)
                        ?: active?.takeIf { it.isOneShot }?.workId?.ifEmpty { null }
                        ?: owners.getString(oneShotWorkIdKey(request.taskId), null)
                } else {
                    null
                }
                val succEdit = owners.edit()
                    .putBoolean(successorFlagKey(request.taskId), true)
                    .putString(successorAccountKey(request.taskId), request.accountId)
                    .putLong(successorEpochKey(request.taskId), epoch)
                    .putLong(successorDueKey(request.taskId), minOf(prevDue, desiredDue))
                    .putString(successorNetworkKey(request.taskId), spec.network.wire)
                    .putBoolean(successorChargingKey(request.taskId), spec.charging)
                if (predWorkId != null) {
                    succEdit.putString(successorPredWorkIdKey(request.taskId), predWorkId)
                } else {
                    succEdit.remove(successorPredWorkIdKey(request.taskId))
                }
                if (!succEdit.commit()) {
                    pendingRestores[request.taskId] = priorSucc
                    throw IllegalStateException("background schedule state was not persisted")
                }
                return
            }

            val prunedOrLive = pruneTerminalOneShotRowLocked(request.taskId)
            val prior = snapshotPriorLocked(request.taskId)
            val priorOneShotEpochMatches = prior.oneShotEpoch == null || prior.oneShotEpoch == epoch
            if (!prunedOrLive &&
                prior.oneShotAccount == request.accountId &&
                priorOneShotEpochMatches &&
                prior.oneShotDue != null &&
                prior.oneShotDue < desiredDue
            ) {
                throw IllegalStateException("one-shot inventory lookup unavailable for ${request.taskId}")
            }
            val priorPeriodicAccount = prior.account
            val takingOverOtherAccount =
                (priorPeriodicAccount != null && priorPeriodicAccount != request.accountId) ||
                    (prior.oneShotAccount != null && prior.oneShotAccount != request.accountId) ||
                    (prior.successorAccount != null && prior.successorAccount != request.accountId)
            val hasLeftoverSuccessor = prior.successorFlag
            val replacingExisting = takingOverOtherAccount ||
                hasLeftoverSuccessor ||
                (prior.oneShotAccount == request.accountId && prior.oneShotDue != null)
            val token = nextTokenLocked(request.taskId, preserveForAccount = request.accountId)

            var existingDue = if (prior.oneShotAccount == request.accountId &&
                priorOneShotEpochMatches &&
                prior.oneShotDue != null
            ) {
                prior.oneShotDue
            } else {
                desiredDue
            }
            if (hasLeftoverSuccessor &&
                prior.successorAccount == request.accountId &&
                prior.successorEpoch == epoch &&
                prior.successorDue != null
            ) {
                existingDue = minOf(existingDue, prior.successorDue)
            }
            val effectiveDue = minOf(existingDue, desiredDue)
            val effectiveDelay = (effectiveDue - clockMs()).coerceAtLeast(0L)

            val work = ExactOutboxWakeWorker.buildOneShotWork(
                request.taskId, request.accountId, epoch, token, effectiveDelay, spec.network, spec.charging,
            )

            val claim = owners.edit()
                .putString(oneShotAccountKey(request.taskId), request.accountId)
                .putLong(oneShotEpochKey(request.taskId), epoch)
                .putLong(oneShotDueKey(request.taskId), effectiveDue)
                .putString(oneShotNetworkKey(request.taskId), spec.network.wire)
                .putBoolean(oneShotChargingKey(request.taskId), spec.charging)
                .putString(oneShotWorkIdKey(request.taskId), work.id.toString())
                .putBoolean(pendingOneShotKey(request.taskId), true)
                .remove(retryingOneShotKey(request.taskId))
                .putLong(tokenKey(request.taskId), token)
            if (replacingExisting) {
                claim.putBoolean(pendingTakeoverKey(request.taskId), true)
                    .putString(pendingTakeoverWorkNameKey(request.taskId), ExactBackgroundSession.uniqueOneShotWorkName(request.taskId))
                    .putString(pendingTakeoverWorkIdKey(request.taskId), work.id.toString())
                    .putString(priorTakeoverKey(request.taskId), ExactBackgroundPriorCodec.encode(prior))
            } else {
                ExactBackgroundPrefs.removeTakeoverKeys(claim, request.taskId)
            }
            if (takingOverOtherAccount) {
                removePeriodicKeys(claim, request.taskId)
                removeSuccessorKeys(claim, request.taskId)
            }
            if (!claim.commit()) {
                pendingRestores[request.taskId] = prior
                throw IllegalStateException("background schedule state was not persisted")
            }

            try {
                scheduler.enqueueUniqueOneTimeWork(
                    ExactBackgroundSession.uniqueOneShotWorkName(request.taskId),
                    ExistingWorkPolicy.REPLACE,
                    work,
                )
            } catch (failure: Throwable) {
                val restoreOneShot = owners.edit()
                putPrior(restoreOneShot, request.taskId, prior)
                if (!restoreOneShot.commit()) {
                    pendingRestores[request.taskId] = prior
                    throw IllegalStateException(
                        "enqueue of ${request.taskId} failed and prior state was not restored",
                        failure,
                    )
                }
                throw failure
            }
            clearRetryAndCleanupStateLocked(request.taskId)
            val needsPeriodicCancel = takingOverOtherAccount &&
                priorPeriodicAccount != null && priorPeriodicAccount != request.accountId
            ExactBackgroundPrefs.commitConfirmOrRollback(owners, pendingRestores, request.taskId) { confirm ->
                confirm.remove(pendingOneShotKey(request.taskId))
                if (needsPeriodicCancel) {
                    val cancelTarget = if (prior.pendingConfirm) "*" else (prior.periodicWorkId ?: "*")
                    confirm.putString(pendingCancelPeriodicKey(request.taskId), cancelTarget)
                }
                ExactBackgroundPrefs.removeTakeoverKeys(confirm, request.taskId)
                if (hasLeftoverSuccessor) removeSuccessorKeys(confirm, request.taskId)
            }
            if (takingOverOtherAccount) {
                active?.revoked?.set(true)
                if (needsPeriodicCancel) {
                    scheduler.cancelUniqueWork(ExactBackgroundSession.uniquePeriodicWorkName(request.taskId))
                    owners.edit().remove(pendingCancelPeriodicKey(request.taskId)).commit()
                }
            }
        }
    }

    fun registerSync(request: ExactBackgroundSyncRequest) {
        require(request.taskId.isNotBlank() && request.taskId.toByteArray(Charsets.UTF_8).size <= 128) {
            "taskId must be 1..=128 non-blank UTF-8 bytes"
        }
        require(request.accountId.isNotBlank()) { "accountId must be non-blank" }
        require(
            request.minIntervalMs in
                ExactBackgroundSession.MIN_SYNC_INTERVAL_MS..ExactBackgroundSession.MAX_SYNC_DURATION_MS,
        ) {
            "minIntervalMs (${request.minIntervalMs}) outside valid bounds"
        }
        val spec = resolveSpec(request.taskId, request.network, request.charging)
        val periodMs = request.minIntervalMs
            .coerceAtLeast(PeriodicWorkRequest.MIN_PERIODIC_INTERVAL_MILLIS)

        synchronized(owners) {
            restorePendingLocked()
            check(resolvePendingTakeoverLocked(request.taskId)) {
                "pending takeover resolution unavailable for ${request.taskId}"
            }
            val now = clockMs()
            val epoch = syncAccountEpochBeforeWriteLocked(request.accountId)
            val specString = "$epoch:$periodMs:${spec.network.wire}:${spec.charging}"
            val priorAccount = owners.getString(accountKey(request.taskId), null)
            val priorSpec = owners.getString(specKey(request.taskId), null)

            if (priorAccount == request.accountId && priorSpec == specString) {
                if (!owners.getBoolean(pendingConfirmKey(request.taskId), false)) {
                    return
                }
            }

            pruneTerminalOneShotRowLocked(request.taskId)
            val prior = snapshotPriorLocked(request.taskId)
            val takingOverOtherAccount =
                (priorAccount != null && priorAccount != request.accountId) ||
                    (prior.oneShotAccount != null && prior.oneShotAccount != request.accountId) ||
                    (prior.successorAccount != null && prior.successorAccount != request.accountId)
            val replacingExisting = takingOverOtherAccount ||
                (priorAccount == request.accountId && priorSpec != null && priorSpec != specString)
            val isRepair = priorAccount == request.accountId && priorSpec == specString && prior.pendingConfirm
            val needsReplacePolicy =
                priorAccount != request.accountId || prior.pendingPolicy == "replace"
            val token = nextTokenLocked(request.taskId, preserveForAccount = request.accountId)
            val targetDueMs = if (isRepair && prior.periodicDue != null) {
                prior.periodicDue
            } else {
                saturatingAdd(now, periodMs)
            }
            val repairDelayMs = if (isRepair && needsReplacePolicy && prior.periodicDue != null) {
                (prior.periodicDue - now).coerceAtLeast(0L)
            } else {
                null
            }
            val installTag = ExactOutboxWakeWorker.newInstallTag()

            val input = Data.Builder()
                .putString(ExactOutboxWakeWorker.KEY_TASK_ID, request.taskId)
                .putString(ExactOutboxWakeWorker.KEY_ACCOUNT_ID, request.accountId)
                .putLong(ExactOutboxWakeWorker.KEY_ACCOUNT_EPOCH, epoch)
                .putLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, token)
                .putBoolean(ExactOutboxWakeWorker.KEY_ONE_SHOT, false)
                .putString(ExactOutboxWakeWorker.KEY_NETWORK, spec.network.wire)
                .putBoolean(ExactOutboxWakeWorker.KEY_CHARGING, spec.charging)
                .putString(ExactOutboxWakeWorker.KEY_PERIODIC_SPEC, specString)
                .build()

            val workBuilder = PeriodicWorkRequestBuilder<ExactOutboxWakeWorker>(periodMs, TimeUnit.MILLISECONDS)
                .setInitialDelay(periodMs, TimeUnit.MILLISECONDS)
                .setConstraints(ExactOutboxWakeWorker.buildConstraints(spec.network, spec.charging))
                .setInputData(input)
                .addTag(ExactBackgroundSession.accountTag(request.accountId))
                .addTag(ExactBackgroundSession.taskTag(request.taskId))
                .addTag(installTag)
            if (repairDelayMs != null) workBuilder.setInitialDelay(repairDelayMs, TimeUnit.MILLISECONDS)
            val work = workBuilder.build()

            val claim = owners.edit()
                .putString(accountKey(request.taskId), request.accountId)
                .putString(specKey(request.taskId), specString)
                .putLong(tokenKey(request.taskId), token)
                .putLong(periodicDueKey(request.taskId), targetDueMs)
                .putString(periodicWorkIdKey(request.taskId), installTag)
                .putBoolean(pendingConfirmKey(request.taskId), true)
                .putString(pendingPolicyKey(request.taskId), if (needsReplacePolicy) "replace" else "update")
            if (replacingExisting) {
                claim.putBoolean(pendingTakeoverKey(request.taskId), true)
                    .putString(pendingTakeoverWorkNameKey(request.taskId), ExactBackgroundSession.uniquePeriodicWorkName(request.taskId))
                    .putString(pendingTakeoverWorkIdKey(request.taskId), installTag)
                    .putString(priorTakeoverKey(request.taskId), ExactBackgroundPriorCodec.encode(prior))
            } else {
                ExactBackgroundPrefs.removeTakeoverKeys(claim, request.taskId)
            }
            if (takingOverOtherAccount) {
                removeOneShotKeys(claim, request.taskId)
                removeSuccessorKeys(claim, request.taskId)
            }
            if (!claim.commit()) {
                pendingRestores[request.taskId] = prior
                throw IllegalStateException("background schedule state was not persisted")
            }

            val policy = if (!needsReplacePolicy) {
                ExistingPeriodicWorkPolicy.UPDATE
            } else {
                ExistingPeriodicWorkPolicy.CANCEL_AND_REENQUEUE
            }
            try {
                scheduler.enqueueUniquePeriodicWork(
                    ExactBackgroundSession.uniquePeriodicWorkName(request.taskId),
                    policy,
                    work,
                )
            } catch (failure: Throwable) {
                val restore = owners.edit()
                putPrior(restore, request.taskId, prior)
                if (!restore.commit()) {
                    pendingRestores[request.taskId] = prior
                    throw IllegalStateException(
                        "enqueue of ${request.taskId} failed and prior state was not restored",
                        failure,
                    )
                }
                throw failure
            }
            ExactBackgroundPrefs.commitConfirmOrRollback(owners, pendingRestores, request.taskId) { confirm ->
                confirm.remove(pendingConfirmKey(request.taskId))
                    .remove(pendingPolicyKey(request.taskId))
                    .remove(pendingCancelPeriodicKey(request.taskId))
                ExactBackgroundPrefs.removeTakeoverKeys(confirm, request.taskId)
            }
            if (takingOverOtherAccount) {
                clearRetryAndCleanupStateLocked(request.taskId)
                activeAttempts[request.taskId]?.revoked?.set(true)
                if (prior.oneShotAccount != null && prior.oneShotAccount != request.accountId) {
                    scheduler.cancelUniqueWork(ExactBackgroundSession.uniqueOneShotWorkName(request.taskId))
                }
            }
        }
    }

    fun unregisterSync(taskId: String): Boolean = synchronized(owners) {
        restorePendingLocked()
        val existed = owners.contains(accountKey(taskId)) ||
            owners.contains(oneShotDueKey(taskId)) ||
            owners.contains(successorFlagKey(taskId)) ||
            owners.getBoolean(pendingTakeoverKey(taskId), false)
        val nextToken = owners.getLong(tokenKey(taskId), 0L) + 1L
        activeAttempts[taskId]?.revoked?.set(true)
        // Atomically withdraw all recurring, one-shot, and successor ownership AND retire the
        // token BEFORE OS cancellation so an interrupted cancel can never resurrect withdrawn work.
        val withdraw = owners.edit()
            .remove(accountKey(taskId))
            .remove(specKey(taskId))
            .remove(periodicDueKey(taskId))
            .remove(periodicWorkIdKey(taskId))
            .putLong(tokenKey(taskId), nextToken)
            .putBoolean(pendingConfirmKey(taskId), true)
            .putString(pendingPolicyKey(taskId), "replace")
            .putString(pendingCancelPeriodicKey(taskId), "*")
        removeOneShotKeys(withdraw, taskId)
        removeSuccessorKeys(withdraw, taskId)
        ExactBackgroundPrefs.removeTakeoverKeys(withdraw, taskId)
        commitOrThrow(withdraw)
        pendingRestores.remove(taskId)
        clearRetryAndCleanupStateLocked(taskId)
        scheduler.cancelUniqueWork(ExactBackgroundSession.uniquePeriodicWorkName(taskId))
        scheduler.cancelUniqueWork(ExactBackgroundSession.uniqueOneShotWorkName(taskId))
        commitOrThrow(
            owners.edit().remove(pendingConfirmKey(taskId)).remove(pendingPolicyKey(taskId)).remove(pendingCancelPeriodicKey(taskId)),
        )
        existed
    }

    fun cancelAccountSchedules(accountId: String): Int = synchronized(owners) {
        // Fence in-memory attempts and epochs unconditionally BEFORE any disk write so a failed
        // persistence commit can never leave active workers unrevoked or WorkManager jobs running.
        for (attempt in activeAttempts.values) {
            if (attempt.accountId == accountId) {
                attempt.revoked.set(true)
            }
        }
        prunePendingRestoresForAccountLocked(accountId)
        val epochKey = ExactOutboxWakeWorker.epochKey(accountId)
        val nextEpoch = maxOf(owners.getLong(epochKey, 0L), inMemoryAccountEpochs[accountId] ?: 0L) + 1L
        inMemoryAccountEpochs[accountId] = nextEpoch

        var firstError: Throwable? = null
        var epochCommitted = false
        try {
            commitOrThrow(owners.edit().putLong(epochKey, nextEpoch))
            epochCommitted = true
            failedSignOutAccounts.remove(accountId)
        } catch (err: Throwable) {
            failedSignOutAccounts.add(accountId)
            firstError = err
        }
        try {
            restorePendingLocked()
        } catch (err: Throwable) {
            if (firstError == null) firstError = err
        }
        val takeoverIds = owners.all.keys
            .filter { it.startsWith("pendingTakeover:") }
            .map { it.removePrefix("pendingTakeover:") }
        for (taskId in takeoverIds) {
            runCatching { resolvePendingTakeoverLocked(taskId) }
        }

        val periodicPrefix = accountKey("")
        val oneShotPrefix = oneShotAccountKey("")
        val successorPrefix = successorAccountKey("")
        val taskIds = LinkedHashSet<String>()
        for ((key, value) in owners.all) {
            if (value == accountId) {
                if (key.startsWith(periodicPrefix)) taskIds += key.removePrefix(periodicPrefix)
                if (key.startsWith(oneShotPrefix)) taskIds += key.removePrefix(oneShotPrefix)
                if (key.startsWith(successorPrefix)) taskIds += key.removePrefix(successorPrefix)
            }
        }
        try {
            scheduler.cancelAllWorkByTag(ExactBackgroundSession.accountTag(accountId))
        } catch (err: Throwable) {
            if (firstError == null) firstError = err
        }
        val editor = owners.edit()
        if (!epochCommitted) {
            editor.putLong(epochKey, nextEpoch)
        }
        for (taskId in taskIds) {
            if (owners.getBoolean(pendingTakeoverKey(taskId), false)) {
                val priorA = owners.getString(priorTakeoverKey(taskId), null)
                    ?.let { ExactBackgroundPriorCodec.decode(it) }
                val hasOtherPriorOwner = priorA != null &&
                    ((priorA.account != null && priorA.account != accountId) ||
                        (priorA.oneShotAccount != null && priorA.oneShotAccount != accountId) ||
                        (priorA.successorAccount != null && priorA.successorAccount != accountId))
                if (hasOtherPriorOwner) continue
            }
            if (owners.getString(accountKey(taskId), null) == accountId) {
                removePeriodicKeys(editor, taskId)
            }
            if (owners.getString(oneShotAccountKey(taskId), null) == accountId) {
                removeOneShotKeys(editor, taskId)
                clearRetryAndCleanupStateLocked(taskId)
            }
            if (owners.getString(successorAccountKey(taskId), null) == accountId) {
                removeSuccessorKeys(editor, taskId)
            }
            ExactBackgroundPrefs.removeTakeoverKeys(editor, taskId)
            editor.putLong(tokenKey(taskId), owners.getLong(tokenKey(taskId), 0L) + 1L)
        }
        try {
            commitOrThrow(editor)
            if (!epochCommitted) {
                failedSignOutAccounts.remove(accountId)
            }
        } catch (err: Throwable) {
            failedSignOutAccounts.add(accountId)
            if (firstError == null) firstError = err
        }
        if (firstError != null) throw firstError
        taskIds.size
    }

    fun accountPartitionEpoch(accountId: String): Long = synchronized(owners) {
        owners.getLong(ExactOutboxWakeWorker.epochKey(accountId), 0L)
    }

    internal fun isInFlight(taskId: String): Boolean = synchronized(owners) {
        activeAttempts.containsKey(taskId)
    }

    companion object {
        internal fun saturatingAdd(a: Long, b: Long): Long {
            val sum = a + b
            return if (((a xor sum) and (b xor sum)) < 0L) Long.MAX_VALUE else sum
        }
    }
}

/**
 * Thin scene call-lease adapter conforming to `ExactBackgroundSyncSlice`.
 * Delegates all scheduling state to the app-owned [ExactBackgroundCoordinator].
 * Destroying a scene releases ONLY this scene handle's call lease and NEVER cancels
 * app-owned WorkManager schedules.
 */
class ExactBackgroundSession(
    private val sessionId: Long,
    private val generation: Long,
    val coordinator: ExactBackgroundCoordinator,
    private val defaultAccountId: String = "default",
) : ExactBackgroundSyncSlice {
    private val rwLock = ReentrantReadWriteLock()
    private var destroyed = false

    private fun checkLease(context: CallContext) {
        check(context.sessionId == sessionId && context.generation == generation) {
            "stale lease for background session $sessionId"
        }
    }

    private inline fun <T> withLiveLease(block: () -> T): T = rwLock.read {
        check(!destroyed) { "ExactBackgroundSession($sessionId) is destroyed" }
        block()
    }

    override suspend fun queryAvailability(
        context: CallContext,
        args: ExactBackground_QueryAvailabilityArgs,
    ): BackgroundAvailability {
        args.validate(); checkLease(context)
        return queryAvailability()
    }

    fun queryAvailability(): BackgroundAvailability = withLiveLease { coordinator.queryAvailability() }

    override suspend fun requestSync(context: CallContext, args: ExactBackground_RequestSyncArgs): Boolean {
        args.validate(); checkLease(context)
        requestSync(ExactBackgroundOneShotRequest(args.taskId, defaultAccountId, args.minDelayMs ?: 0L))
        return true
    }

    override suspend fun registerSync(context: CallContext, args: ExactBackground_RegisterSyncArgs): Boolean {
        args.validate(); checkLease(context)
        registerSync(ExactBackgroundSyncRequest(args.taskId, defaultAccountId, args.minIntervalMs))
        return true
    }

    override suspend fun unregisterSync(context: CallContext, args: ExactBackground_UnregisterSyncArgs): Boolean {
        args.validate(); checkLease(context)
        return unregisterSync(args.taskId)
    }

    fun requestSync(request: ExactBackgroundOneShotRequest) = withLiveLease { coordinator.requestSync(request) }
    fun registerSync(request: ExactBackgroundSyncRequest) = withLiveLease { coordinator.registerSync(request) }
    fun unregisterSync(taskId: String): Boolean = withLiveLease { coordinator.unregisterSync(taskId) }
    fun cancelAccountSchedules(accountId: String): Int = withLiveLease { coordinator.cancelAccountSchedules(accountId) }
    fun accountPartitionEpoch(accountId: String): Long = coordinator.accountPartitionEpoch(accountId)

    override fun destroy(sessionId: Long) {
        if (sessionId != this.sessionId) return
        destroy()
    }

    /** Releases ONLY this scene handle's call lease; app-owned WorkManager schedules survive. */
    fun destroy() {
        rwLock.write { destroyed = true }
    }

    companion object {
        const val MIN_SYNC_INTERVAL_MS: Long = 15_000L
        const val MAX_SYNC_DURATION_MS: Long = 31_536_000_000L
        const val OWNERS_PREFS = "exact.background.owners"

        fun accountTag(accountId: String): String = "exact.bg.account.$accountId"
        fun taskTag(taskId: String): String = "exact.bg.tasktag.$taskId"
        fun uniquePeriodicWorkName(taskId: String): String = "exact.bg.task.$taskId"
        fun uniqueOneShotWorkName(taskId: String): String = "exact.bg.oneshot.$taskId"
    }
}
