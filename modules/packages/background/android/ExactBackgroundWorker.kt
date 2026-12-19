package exact.modules.exact_background

import android.content.Context
import android.content.SharedPreferences
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.Data
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.ListenableWorker
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequest
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequest
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkerFactory
import androidx.work.WorkerParameters
import kotlinx.coroutines.CancellationException
import java.util.UUID
import java.util.concurrent.TimeUnit

enum class ExactBackgroundNetworkMode(val wire: String) {
    ANY("any"),
    CONNECTED("connected"),
    UNMETERED("unmetered"),
}

data class ExactBackgroundTaskSpec(
    val taskId: String,
    val network: ExactBackgroundNetworkMode = ExactBackgroundNetworkMode.CONNECTED,
    val charging: Boolean = false,
)

data class ExactBackgroundSyncRequest(
    val taskId: String,
    val accountId: String,
    val minIntervalMs: Long,
    val network: ExactBackgroundNetworkMode = ExactBackgroundNetworkMode.CONNECTED,
    val charging: Boolean = false,
)

data class ExactBackgroundOneShotRequest(
    val taskId: String,
    val accountId: String,
    val minDelayMs: Long = 0L,
    val network: ExactBackgroundNetworkMode = ExactBackgroundNetworkMode.CONNECTED,
    val charging: Boolean = false,
)

enum class ExactWakeOutcome {
    DRAINED,
    UNKNOWN,
    BUDGET_EXHAUSTED,
}

/**
 * Attempt-bound revocable authority checked at every durable owner admission boundary
 * (`LLP 1266.003` D1/D4). Serializes short durable claims and interruption writes with
 * sign-out, unregister, and takeover revocation without holding locks across I/O.
 */
class ExactBackgroundWakeAuthority internal constructor(
    val taskId: String,
    val accountId: String,
    val accountPartitionEpoch: Long,
    val registrationToken: Long,
    private val coordinator: ExactBackgroundCoordinator,
    private val attempt: ExactBackgroundCoordinator.ActiveAttempt,
) {
    fun <T> claim(work: () -> T): T? = coordinator.admitClaim(taskId, attempt, work)

    fun isCurrent(): Boolean =
        coordinator.checkAttemptStatus(taskId, attempt) == ExactBackgroundCoordinator.AttemptStatus.CURRENT

    internal fun status(): ExactBackgroundCoordinator.AttemptStatus =
        coordinator.checkAttemptStatus(taskId, attempt)
}

interface ExactBackgroundStoreOwnerWake {
    suspend fun drainOutbox(wake: ExactBackgroundWakeAuthority): ExactWakeOutcome
    fun recordInterruptedUnknown(taskId: String, accountId: String, reason: String)
}

internal data class ExactBackgroundPriorSpec(
    val account: String?,
    val spec: String?,
    val token: Long?,
    val pendingConfirm: Boolean,
    val pendingPolicy: String?,
    val periodicDue: Long?,
    val periodicWorkId: String?,
    val oneShotAccount: String?,
    val oneShotEpoch: Long?,
    val oneShotDue: Long?,
    val oneShotNetwork: String?,
    val oneShotCharging: Boolean,
    val oneShotWorkId: String?,
    val pendingOneShot: Boolean,
    val pendingTakeover: Boolean,
    val pendingTakeoverWorkName: String?,
    val pendingTakeoverWorkId: String?,
    val priorTakeover: String?,
    val retryingOneShot: Boolean,
    val successorFlag: Boolean,
    val successorAccount: String?,
    val successorEpoch: Long?,
    val successorDue: Long?,
    val successorNetwork: String?,
    val successorCharging: Boolean,
    val successorPredWorkId: String?,
)

internal object ExactBackgroundPriorCodec {
    private fun esc(value: String): String =
        value.replace("\\", "\\\\").replace("\n", "\\n").replace("=", "\\e")

    private fun unesc(value: String): String {
        val sb = StringBuilder(value.length)
        var i = 0
        while (i < value.length) {
            val c = value[i]
            if (c == '\\' && i + 1 < value.length) {
                when (value[i + 1]) {
                    '\\' -> sb.append('\\')
                    'n' -> sb.append('\n')
                    'e' -> sb.append('=')
                    else -> sb.append(value[i + 1])
                }
                i += 2
            } else {
                sb.append(c)
                i += 1
            }
        }
        return sb.toString()
    }

    fun encode(p: ExactBackgroundPriorSpec): String {
        val lines = ArrayList<String>()
        fun addS(k: String, v: String?) { if (v != null) lines += "$k=${esc(v)}" }
        fun addL(k: String, v: Long?) { if (v != null) lines += "$k=$v" }
        fun addB(k: String, v: Boolean) { if (v) lines += "$k=1" }
        addS("a", p.account); addS("s", p.spec); addL("t", p.token)
        addB("pc", p.pendingConfirm); addS("pp", p.pendingPolicy); addL("pd", p.periodicDue); addS("pw", p.periodicWorkId)
        addS("oa", p.oneShotAccount); addL("oe", p.oneShotEpoch); addL("od", p.oneShotDue)
        addS("on", p.oneShotNetwork); addB("oc", p.oneShotCharging); addS("ow", p.oneShotWorkId)
        addB("po", p.pendingOneShot); addB("ro", p.retryingOneShot)
        addB("sf", p.successorFlag); addS("sa", p.successorAccount); addL("se", p.successorEpoch)
        addL("sd", p.successorDue); addS("sn", p.successorNetwork); addB("sc", p.successorCharging)
        addS("sp", p.successorPredWorkId)
        return lines.joinToString("\n")
    }

    fun decode(raw: String): ExactBackgroundPriorSpec {
        val map = HashMap<String, String>()
        for (line in raw.split('\n')) {
            val idx = line.indexOf('=')
            if (idx > 0) map[line.substring(0, idx)] = unesc(line.substring(idx + 1))
        }
        return ExactBackgroundPriorSpec(
            account = map["a"],
            spec = map["s"],
            token = map["t"]?.toLongOrNull(),
            pendingConfirm = map["pc"] == "1",
            pendingPolicy = map["pp"],
            periodicDue = map["pd"]?.toLongOrNull(),
            periodicWorkId = map["pw"],
            oneShotAccount = map["oa"],
            oneShotEpoch = map["oe"]?.toLongOrNull(),
            oneShotDue = map["od"]?.toLongOrNull(),
            oneShotNetwork = map["on"],
            oneShotCharging = map["oc"] == "1",
            oneShotWorkId = map["ow"],
            pendingOneShot = map["po"] == "1",
            pendingTakeover = false,
            pendingTakeoverWorkName = null,
            pendingTakeoverWorkId = null,
            priorTakeover = null,
            retryingOneShot = map["ro"] == "1",
            successorFlag = map["sf"] == "1",
            successorAccount = map["sa"],
            successorEpoch = map["se"]?.toLongOrNull(),
            successorDue = map["sd"]?.toLongOrNull(),
            successorNetwork = map["sn"],
            successorCharging = map["sc"] == "1",
            successorPredWorkId = map["sp"],
        )
    }
}

internal object ExactBackgroundPrefs {
    fun accountKey(taskId: String): String = "account:${ExactBackgroundSession.uniquePeriodicWorkName(taskId)}"
    fun specKey(taskId: String): String = "spec:${ExactBackgroundSession.uniquePeriodicWorkName(taskId)}"
    fun tokenKey(taskId: String): String = "token:$taskId"
    fun pendingConfirmKey(taskId: String): String = "pendingConfirm:$taskId"
    fun pendingPolicyKey(taskId: String): String = "pendingPolicy:$taskId"
    fun periodicDueKey(taskId: String): String = "periodicDue:$taskId"
    fun periodicWorkIdKey(taskId: String): String = "periodicWorkId:$taskId"
    fun oneShotDueKey(taskId: String): String = "oneshotDue:$taskId"
    fun oneShotAccountKey(taskId: String): String = "oneshotAccount:$taskId"
    fun oneShotEpochKey(taskId: String): String = "oneshotEpoch:$taskId"
    fun oneShotNetworkKey(taskId: String): String = "oneshotNet:$taskId"
    fun oneShotChargingKey(taskId: String): String = "oneshotCharging:$taskId"
    fun oneShotWorkIdKey(taskId: String): String = "oneshotWorkId:$taskId"
    fun pendingOneShotKey(taskId: String): String = "pendingOneShot:$taskId"
    fun pendingTakeoverKey(taskId: String): String = "pendingTakeover:$taskId"
    fun pendingTakeoverWorkNameKey(taskId: String): String = "pendingTakeoverWorkName:$taskId"
    fun pendingTakeoverWorkIdKey(taskId: String): String = "pendingTakeoverWorkId:$taskId"
    fun priorTakeoverKey(taskId: String): String = "priorTakeover:$taskId"
    fun pendingCancelPeriodicKey(taskId: String): String = "pendingCancelPeriodic:$taskId"
    fun retryingOneShotKey(taskId: String): String = "retryingOneShot:$taskId"
    fun successorFlagKey(taskId: String): String = "successor:$taskId"
    fun successorAccountKey(taskId: String): String = "successorAccount:$taskId"
    fun successorEpochKey(taskId: String): String = "successorEpoch:$taskId"
    fun successorDueKey(taskId: String): String = "successorDue:$taskId"
    fun successorNetworkKey(taskId: String): String = "successorNet:$taskId"
    fun successorChargingKey(taskId: String): String = "successorCharging:$taskId"
    fun successorPredWorkIdKey(taskId: String): String = "successorPredWorkId:$taskId"

    private fun SharedPreferences.optLong(key: String): Long? = if (contains(key)) getLong(key, 0L) else null
    private fun SharedPreferences.Editor.putStr(k: String, v: String?) { if (v == null) remove(k) else putString(k, v) }
    private fun SharedPreferences.Editor.putLng(k: String, v: Long?) { if (v == null) remove(k) else putLong(k, v) }
    private fun SharedPreferences.Editor.putFlag(k: String, v: Boolean) { if (v) putBoolean(k, true) else remove(k) }

    fun snapshotPrior(owners: SharedPreferences, taskId: String): ExactBackgroundPriorSpec = ExactBackgroundPriorSpec(
        account = owners.getString(accountKey(taskId), null),
        spec = owners.getString(specKey(taskId), null),
        token = owners.optLong(tokenKey(taskId)),
        pendingConfirm = owners.getBoolean(pendingConfirmKey(taskId), false),
        pendingPolicy = owners.getString(pendingPolicyKey(taskId), null),
        periodicDue = owners.optLong(periodicDueKey(taskId)),
        periodicWorkId = owners.getString(periodicWorkIdKey(taskId), null),
        oneShotAccount = owners.getString(oneShotAccountKey(taskId), null),
        oneShotEpoch = owners.optLong(oneShotEpochKey(taskId)),
        oneShotDue = owners.optLong(oneShotDueKey(taskId)),
        oneShotNetwork = owners.getString(oneShotNetworkKey(taskId), null),
        oneShotCharging = owners.getBoolean(oneShotChargingKey(taskId), false),
        oneShotWorkId = owners.getString(oneShotWorkIdKey(taskId), null),
        pendingOneShot = owners.getBoolean(pendingOneShotKey(taskId), false),
        pendingTakeover = owners.getBoolean(pendingTakeoverKey(taskId), false),
        pendingTakeoverWorkName = owners.getString(pendingTakeoverWorkNameKey(taskId), null),
        pendingTakeoverWorkId = owners.getString(pendingTakeoverWorkIdKey(taskId), null),
        priorTakeover = owners.getString(priorTakeoverKey(taskId), null),
        retryingOneShot = owners.getBoolean(retryingOneShotKey(taskId), false),
        successorFlag = owners.getBoolean(successorFlagKey(taskId), false),
        successorAccount = owners.getString(successorAccountKey(taskId), null),
        successorEpoch = owners.optLong(successorEpochKey(taskId)),
        successorDue = owners.optLong(successorDueKey(taskId)),
        successorNetwork = owners.getString(successorNetworkKey(taskId), null),
        successorCharging = owners.getBoolean(successorChargingKey(taskId), false),
        successorPredWorkId = owners.getString(successorPredWorkIdKey(taskId), null),
    )

    fun putPrior(editor: SharedPreferences.Editor, taskId: String, prior: ExactBackgroundPriorSpec) {
        editor.putStr(accountKey(taskId), prior.account)
        editor.putStr(specKey(taskId), prior.spec)
        editor.putLng(tokenKey(taskId), prior.token)
        editor.putFlag(pendingConfirmKey(taskId), prior.pendingConfirm)
        editor.putStr(pendingPolicyKey(taskId), prior.pendingPolicy)
        editor.putLng(periodicDueKey(taskId), prior.periodicDue)
        editor.putStr(periodicWorkIdKey(taskId), prior.periodicWorkId)
        editor.putStr(oneShotAccountKey(taskId), prior.oneShotAccount)
        editor.putLng(oneShotEpochKey(taskId), prior.oneShotEpoch)
        editor.putLng(oneShotDueKey(taskId), prior.oneShotDue)
        editor.putStr(oneShotNetworkKey(taskId), prior.oneShotNetwork)
        editor.putBoolean(oneShotChargingKey(taskId), prior.oneShotCharging)
        editor.putStr(oneShotWorkIdKey(taskId), prior.oneShotWorkId)
        editor.putFlag(pendingOneShotKey(taskId), prior.pendingOneShot)
        editor.putFlag(pendingTakeoverKey(taskId), prior.pendingTakeover)
        editor.putStr(pendingTakeoverWorkNameKey(taskId), prior.pendingTakeoverWorkName)
        editor.putStr(pendingTakeoverWorkIdKey(taskId), prior.pendingTakeoverWorkId)
        editor.putStr(priorTakeoverKey(taskId), prior.priorTakeover)
        editor.putFlag(retryingOneShotKey(taskId), prior.retryingOneShot)
        if (prior.successorFlag) {
            editor.putBoolean(successorFlagKey(taskId), true)
            editor.putStr(successorAccountKey(taskId), prior.successorAccount)
            editor.putLng(successorEpochKey(taskId), prior.successorEpoch)
            editor.putLng(successorDueKey(taskId), prior.successorDue)
            editor.putStr(successorNetworkKey(taskId), prior.successorNetwork)
            editor.putBoolean(successorChargingKey(taskId), prior.successorCharging)
            editor.putStr(successorPredWorkIdKey(taskId), prior.successorPredWorkId)
        } else {
            removeSuccessorKeys(editor, taskId)
        }
    }

    fun removePeriodicKeys(editor: SharedPreferences.Editor, taskId: String) {
        editor
            .remove(accountKey(taskId))
            .remove(specKey(taskId))
            .remove(periodicDueKey(taskId))
            .remove(periodicWorkIdKey(taskId))
            .remove(pendingConfirmKey(taskId))
            .remove(pendingPolicyKey(taskId))
    }

    fun removeTakeoverKeys(editor: SharedPreferences.Editor, taskId: String) {
        editor
            .remove(pendingTakeoverKey(taskId))
            .remove(pendingTakeoverWorkNameKey(taskId))
            .remove(pendingTakeoverWorkIdKey(taskId))
            .remove(priorTakeoverKey(taskId))
    }

    fun removeOneShotKeys(editor: SharedPreferences.Editor, taskId: String) {
        editor
            .remove(oneShotDueKey(taskId))
            .remove(oneShotAccountKey(taskId))
            .remove(oneShotEpochKey(taskId))
            .remove(oneShotNetworkKey(taskId))
            .remove(oneShotChargingKey(taskId))
            .remove(oneShotWorkIdKey(taskId))
            .remove(pendingOneShotKey(taskId))
            .remove(retryingOneShotKey(taskId))
    }

    fun removeSuccessorKeys(editor: SharedPreferences.Editor, taskId: String) {
        editor
            .remove(successorFlagKey(taskId))
            .remove(successorAccountKey(taskId))
            .remove(successorEpochKey(taskId))
            .remove(successorDueKey(taskId))
            .remove(successorNetworkKey(taskId))
            .remove(successorChargingKey(taskId))
            .remove(successorPredWorkIdKey(taskId))
    }

    fun verifyRestoredPrior(
        prior: ExactBackgroundPriorSpec,
        taskId: String,
        scheduler: ExactWorkScheduler,
    ): ExactBackgroundPriorSpec? {
        var verified = prior
        if (verified.account != null) {
            if (verified.periodicWorkId != null) {
                val perAlive = scheduler.isWorkInstalled(
                    ExactBackgroundSession.uniquePeriodicWorkName(taskId),
                    verified.periodicWorkId,
                ) ?: return null
                if (!perAlive) {
                    verified = if (verified.pendingConfirm) {
                        verified.copy(periodicWorkId = null, pendingPolicy = "replace")
                    } else {
                        verified.copy(
                            account = null,
                            spec = null,
                            periodicDue = null,
                            periodicWorkId = null,
                            pendingConfirm = false,
                            pendingPolicy = null,
                        )
                    }
                }
            } else {
                verified = verified.copy(pendingConfirm = true, pendingPolicy = "replace")
            }
        }
        if (verified.oneShotAccount != null) {
            if (verified.pendingOneShot) {
                // Pending installation still awaits repair (e.g. interrupted constraint rebind);
                // preserve its candidate ID, retry flag, and predecessor link for reconcilePendingOneShot.
            } else if (verified.oneShotWorkId != null) {
                val osAlive = scheduler.isWorkInstalled(
                    ExactBackgroundSession.uniqueOneShotWorkName(taskId),
                    verified.oneShotWorkId,
                ) ?: return null
                if (!osAlive) {
                    verified = verified.copy(
                        oneShotAccount = null,
                        oneShotEpoch = null,
                        oneShotDue = null,
                        oneShotNetwork = null,
                        oneShotCharging = false,
                        oneShotWorkId = null,
                        pendingOneShot = false,
                        retryingOneShot = false,
                        successorPredWorkId = null,
                    )
                }
            } else {
                verified = verified.copy(
                    pendingOneShot = true,
                    retryingOneShot = false,
                    successorPredWorkId = null,
                )
            }
        } else if (verified.successorPredWorkId != null) {
            val predAlive = scheduler.isWorkInstalled(
                ExactBackgroundSession.uniqueOneShotWorkName(taskId),
                verified.successorPredWorkId,
            ) ?: return null
            if (!predAlive) {
                verified = verified.copy(successorPredWorkId = null)
            }
        }
        return verified
    }

    private fun rollbackPrior(
        owners: SharedPreferences,
        pendingRestores: MutableMap<String, ExactBackgroundPriorSpec>,
        taskId: String,
        prior: ExactBackgroundPriorSpec,
    ) {
        val restore = owners.edit()
        putPrior(restore, taskId, prior)
        if (!restore.commit()) {
            pendingRestores[taskId] = prior
        }
    }

    fun rebindUpgradedTask(
        owners: SharedPreferences,
        scheduler: ExactWorkScheduler,
        clockMs: () -> Long,
        pendingRestores: MutableMap<String, ExactBackgroundPriorSpec>,
        taskId: String,
        accountId: String,
        epoch: Long,
        isOneShot: Boolean,
        decl: ExactBackgroundTaskSpec,
    ): Boolean {
        // Preserve the existing owner token across same-owner constraint upgrades so updating
        // periodic or one-shot work never invalidates its sibling schedule; strict admission
        // already rejects pre-upgrade workers on expectedNetwork/expectedCharging mismatch.
        val token = owners.getLong(tokenKey(taskId), 0L).takeIf { it > 0L } ?: 1L
        val prior = snapshotPrior(owners, taskId)
        if (isOneShot) {
            if (owners.getString(oneShotNetworkKey(taskId), null) == decl.network.wire &&
                owners.getBoolean(oneShotChargingKey(taskId), false) == decl.charging &&
                !owners.getBoolean(pendingOneShotKey(taskId), false)
            ) {
                return true
            }
            val dueMs = owners.getLong(oneShotDueKey(taskId), clockMs())
            val delayMs = (dueMs - clockMs()).coerceAtLeast(0L)
            val work = ExactOutboxWakeWorker.buildOneShotWork(
                taskId, accountId, epoch, token, delayMs, decl.network, decl.charging,
            )
            val oldWorkId = owners.getString(oneShotWorkIdKey(taskId), null)
            val transferPred = oldWorkId != null &&
                owners.getString(successorPredWorkIdKey(taskId), null) == oldWorkId
            val rebindEdit = owners.edit()
                .putLong(tokenKey(taskId), token)
                .putString(oneShotNetworkKey(taskId), decl.network.wire)
                .putBoolean(oneShotChargingKey(taskId), decl.charging)
                .putString(oneShotWorkIdKey(taskId), work.id.toString())
                .putBoolean(pendingOneShotKey(taskId), true)
            if (transferPred) rebindEdit.putString(successorPredWorkIdKey(taskId), work.id.toString())
            if (!rebindEdit.commit()) {
                rollbackPrior(owners, pendingRestores, taskId, prior)
                return false
            }
            return try {
                scheduler.enqueueUniqueOneTimeWork(
                    ExactBackgroundSession.uniqueOneShotWorkName(taskId),
                    ExistingWorkPolicy.REPLACE,
                    work,
                )
                confirmPendingOneShot(owners, pendingRestores, taskId)
                true
            } catch (_: Throwable) {
                rollbackPrior(owners, pendingRestores, taskId, prior)
                false
            }
        }
        val specParts = owners.getString(specKey(taskId), null)?.split(":") ?: return false
        val periodMs = specParts.getOrNull(1)?.toLongOrNull()
            ?.coerceAtLeast(PeriodicWorkRequest.MIN_PERIODIC_INTERVAL_MILLIS) ?: return false
        val newSpec = "$epoch:$periodMs:${decl.network.wire}:${decl.charging}"
        val specMatches = owners.getString(specKey(taskId), null) == newSpec
        if (specMatches && !owners.getBoolean(pendingConfirmKey(taskId), false)) {
            return true
        }
        if (specMatches && prior.pendingConfirm && prior.periodicWorkId != null) {
            val installed = scheduler.isWorkInstalled(
                ExactBackgroundSession.uniquePeriodicWorkName(taskId),
                prior.periodicWorkId,
            )
            if (installed == true) {
                confirmPendingPeriodic(owners, pendingRestores, taskId)
                return true
            }
            if (installed == null) return false
        }
        val policy = if (prior.pendingPolicy == "replace") {
            ExistingPeriodicWorkPolicy.CANCEL_AND_REENQUEUE
        } else {
            ExistingPeriodicWorkPolicy.UPDATE
        }
        val repairDelayMs = if (policy == ExistingPeriodicWorkPolicy.CANCEL_AND_REENQUEUE && prior.periodicDue != null) {
            (prior.periodicDue - clockMs()).coerceAtLeast(0L)
        } else {
            null
        }
        val installTag = ExactOutboxWakeWorker.newInstallTag()
        val work = ExactOutboxWakeWorker.buildPeriodicWork(
            taskId, accountId, epoch, token, periodMs, decl, newSpec, repairDelayMs, installTag,
        )
        val updated = owners.edit()
            .putString(specKey(taskId), newSpec)
            .putLong(tokenKey(taskId), token)
            .putString(periodicWorkIdKey(taskId), installTag)
            .putBoolean(pendingConfirmKey(taskId), true)
            .putString(pendingPolicyKey(taskId), if (policy == ExistingPeriodicWorkPolicy.UPDATE) "update" else "replace")
            .commit()
        if (!updated) {
            rollbackPrior(owners, pendingRestores, taskId, prior)
            return false
        }
        return try {
            scheduler.enqueueUniquePeriodicWork(
                ExactBackgroundSession.uniquePeriodicWorkName(taskId),
                policy,
                work,
            )
            confirmPendingPeriodic(owners, pendingRestores, taskId)
            true
        } catch (_: Throwable) {
            rollbackPrior(owners, pendingRestores, taskId, prior)
            false
        }
    }

    fun reconcilePendingOneShot(
        owners: SharedPreferences,
        scheduler: ExactWorkScheduler,
        clockMs: () -> Long,
        pendingRestores: MutableMap<String, ExactBackgroundPriorSpec>,
        declaredTasks: Map<String, ExactBackgroundTaskSpec>,
        strictDeclarations: Boolean,
        taskId: String,
        token: Long,
        isEpochCurrent: (String, Long) -> Boolean,
    ) {
        if (!owners.getBoolean(pendingOneShotKey(taskId), false)) return
        // Quarantine unconfirmed cross-account takeovers so a rejected enqueue + failed rollback
        // can never replay onto REPLACE after restart; an already-enqueued worker confirms on admission.
        if (owners.getBoolean(pendingTakeoverKey(taskId), false)) return
        val accountId = owners.getString(oneShotAccountKey(taskId), null)
        val epoch = owners.getLong(oneShotEpochKey(taskId), -1L)
        if (accountId == null ||
            !isEpochCurrent(accountId, epoch) ||
            (strictDeclarations && taskId !in declaredTasks)
        ) {
            val editor = owners.edit()
            removeOneShotKeys(editor, taskId)
            editor.commit()
            return
        }
        val dueMs = owners.getLong(oneShotDueKey(taskId), clockMs())
        val declared = declaredTasks[taskId]
        val storedNetWire = owners.getString(oneShotNetworkKey(taskId), "connected") ?: "connected"
        val storedChg = owners.getBoolean(oneShotChargingKey(taskId), false)
        val net = declared?.network
            ?: ExactBackgroundNetworkMode.values().firstOrNull { it.wire == storedNetWire }
            ?: ExactBackgroundNetworkMode.CONNECTED
        val charging = declared?.charging ?: storedChg
        val oldWorkId = owners.getString(oneShotWorkIdKey(taskId), null)
        if (oldWorkId != null && storedNetWire == net.wire && storedChg == charging) {
            val alreadyInstalled = scheduler.isWorkInstalled(
                ExactBackgroundSession.uniqueOneShotWorkName(taskId),
                oldWorkId,
            ) ?: return
            if (alreadyInstalled) {
                confirmPendingOneShot(owners, pendingRestores, taskId)
                return
            }
        }
        val delayMs = (dueMs - clockMs()).coerceAtLeast(0L)
        val work = ExactOutboxWakeWorker.buildOneShotWork(
            taskId, accountId, epoch, token, delayMs, net, charging,
        )
        val transferPred = oldWorkId != null &&
            owners.getString(successorPredWorkIdKey(taskId), null) == oldWorkId
        val prior = snapshotPrior(owners, taskId)
        val edit = owners.edit()
            .putLong(tokenKey(taskId), token)
            .putString(oneShotNetworkKey(taskId), net.wire)
            .putBoolean(oneShotChargingKey(taskId), charging)
            .putString(oneShotWorkIdKey(taskId), work.id.toString())
        if (transferPred) edit.putString(successorPredWorkIdKey(taskId), work.id.toString())
        // Persist token BEFORE enqueue so an immediately running worker is never rejected.
        if (!edit.commit()) {
            rollbackPrior(owners, pendingRestores, taskId, prior)
            throw IllegalStateException("background schedule state was not persisted")
        }
        try {
            scheduler.enqueueUniqueOneTimeWork(
                ExactBackgroundSession.uniqueOneShotWorkName(taskId),
                ExistingWorkPolicy.REPLACE,
                work,
            )
        } catch (failure: Throwable) {
            rollbackPrior(owners, pendingRestores, taskId, prior)
            throw failure
        }
        confirmPendingOneShot(owners, pendingRestores, taskId)
    }

    fun confirmPendingOneShot(
        owners: SharedPreferences,
        pendingRestores: MutableMap<String, ExactBackgroundPriorSpec>,
        taskId: String,
    ): Boolean = commitConfirmOrRollback(owners, pendingRestores, taskId) {
        it.remove(pendingOneShotKey(taskId))
    }

    fun confirmPendingPeriodic(
        owners: SharedPreferences,
        pendingRestores: MutableMap<String, ExactBackgroundPriorSpec>,
        taskId: String,
    ): Boolean = commitConfirmOrRollback(owners, pendingRestores, taskId) {
        it.remove(pendingConfirmKey(taskId))
            .remove(pendingPolicyKey(taskId))
            .remove(pendingCancelPeriodicKey(taskId))
    }

    fun commitConfirmOrRollback(
        owners: SharedPreferences,
        pendingRestores: MutableMap<String, ExactBackgroundPriorSpec>,
        taskId: String,
        edit: (SharedPreferences.Editor) -> Unit,
    ): Boolean {
        val pendingSnapshot = snapshotPrior(owners, taskId)
        val priorCancelPeriodic = owners.getString(pendingCancelPeriodicKey(taskId), null)
        val editor = owners.edit()
        edit(editor)
        if (!editor.commit()) {
            val restore = owners.edit()
            putPrior(restore, taskId, pendingSnapshot)
            restore.putStr(pendingCancelPeriodicKey(taskId), priorCancelPeriodic)
            if (!restore.commit()) {
                pendingRestores[taskId] = pendingSnapshot
            }
            return false
        }
        return true
    }

    fun pruneTerminalOneShotRow(
        owners: SharedPreferences,
        scheduler: ExactWorkScheduler,
        taskId: String,
    ): Int {
        // Returns 1 if live/pending/unidentified, 0 if lookup/commit unavailable, -1 if retired.
        if (owners.getBoolean(pendingOneShotKey(taskId), false)) return 1
        val workId = owners.getString(oneShotWorkIdKey(taskId), null) ?: return 1
        val installed = scheduler.isWorkInstalled(ExactBackgroundSession.uniqueOneShotWorkName(taskId), workId)
            ?: return 0
        if (installed) return 1
        val editor = owners.edit()
        removeOneShotKeys(editor, taskId)
        if (owners.getString(successorPredWorkIdKey(taskId), null) == workId) {
            editor.remove(successorPredWorkIdKey(taskId))
        }
        return if (editor.commit()) -1 else 0
    }

    fun consumeCoveredSuccessor(
        owners: SharedPreferences,
        pendingRestores: MutableMap<String, ExactBackgroundPriorSpec>,
        declaredTasks: Map<String, ExactBackgroundTaskSpec>,
        taskId: String,
        accountId: String,
        epoch: Long,
        dueMs: Long,
        networkWire: String,
        charging: Boolean,
        admittedAtMs: Long? = null,
    ): Boolean {
        if (!owners.getBoolean(successorFlagKey(taskId), false)) return true
        if (owners.getString(successorPredWorkIdKey(taskId), null) != null) return true
        val succAccount = owners.getString(successorAccountKey(taskId), null)
        val succEpoch = owners.getLong(successorEpochKey(taskId), -1L)
        if (succAccount != accountId || succEpoch != epoch) return true
        val succDue = owners.getLong(successorDueKey(taskId), Long.MIN_VALUE)
        val covered = dueMs <= succDue || (admittedAtMs != null && succDue <= admittedAtMs)
        if (!covered) return true
        val declared = declaredTasks[taskId]
        val succNetWire = declared?.network?.wire
            ?: (owners.getString(successorNetworkKey(taskId), "connected") ?: "connected")
        val succCharging = declared?.charging
            ?: owners.getBoolean(successorChargingKey(taskId), false)
        if (networkWire != succNetWire || charging != succCharging) return true
        val prior = snapshotPrior(owners, taskId)
        val clear = owners.edit()
        removeSuccessorKeys(clear, taskId)
        if (!clear.commit()) {
            rollbackPrior(owners, pendingRestores, taskId, prior)
            return false
        }
        return true
    }

    fun prunePriorForAccount(p: ExactBackgroundPriorSpec, accountId: String): ExactBackgroundPriorSpec? {
        if (p.pendingTakeover && p.priorTakeover != null) {
            val priorA = ExactBackgroundPriorCodec.decode(p.priorTakeover)
            val hasOtherPriorOwner =
                (priorA.account != null && priorA.account != accountId) ||
                    (priorA.oneShotAccount != null && priorA.oneShotAccount != accountId) ||
                    (priorA.successorAccount != null && priorA.successorAccount != accountId)
            if (hasOtherPriorOwner) return null
        }
        val clearPeriodic = p.account == accountId
        val clearOneShot = p.oneShotAccount == accountId
        val clearSuccessor = p.successorAccount == accountId
        if (!clearPeriodic && !clearOneShot && !clearSuccessor) return null
        return p.copy(
            account = if (clearPeriodic) null else p.account,
            spec = if (clearPeriodic) null else p.spec,
            pendingConfirm = if (clearPeriodic) false else p.pendingConfirm,
            pendingPolicy = if (clearPeriodic) null else p.pendingPolicy,
            periodicDue = if (clearPeriodic) null else p.periodicDue,
            periodicWorkId = if (clearPeriodic) null else p.periodicWorkId,
            oneShotAccount = if (clearOneShot) null else p.oneShotAccount,
            oneShotEpoch = if (clearOneShot) null else p.oneShotEpoch,
            oneShotDue = if (clearOneShot) null else p.oneShotDue,
            oneShotNetwork = if (clearOneShot) null else p.oneShotNetwork,
            oneShotCharging = if (clearOneShot) false else p.oneShotCharging,
            oneShotWorkId = if (clearOneShot) null else p.oneShotWorkId,
            pendingOneShot = if (clearOneShot) false else p.pendingOneShot,
            pendingTakeover = if (clearOneShot || clearPeriodic) false else p.pendingTakeover,
            pendingTakeoverWorkName = if (clearOneShot || clearPeriodic) null else p.pendingTakeoverWorkName,
            pendingTakeoverWorkId = if (clearOneShot || clearPeriodic) null else p.pendingTakeoverWorkId,
            priorTakeover = if (clearOneShot || clearPeriodic) null else p.priorTakeover,
            retryingOneShot = if (clearOneShot) false else p.retryingOneShot,
            successorFlag = if (clearSuccessor) false else p.successorFlag,
            successorAccount = if (clearSuccessor) null else p.successorAccount,
            successorEpoch = if (clearSuccessor) null else p.successorEpoch,
            successorDue = if (clearSuccessor) null else p.successorDue,
            successorNetwork = if (clearSuccessor) null else p.successorNetwork,
            successorCharging = if (clearSuccessor) false else p.successorCharging,
            successorPredWorkId = if (clearSuccessor || clearOneShot) null else p.successorPredWorkId,
        )
    }
}

/**
 * WorkManager CoroutineWorker re-entering the LLP 1192 D4 store owner.
 * Uses the app-owned [ExactBackgroundCoordinator] for in-memory active-attempt tracking (zero
 * stale persisted active flags after process death), passes an attempt-bound
 * [ExactBackgroundWakeAuthority] to the store owner, distinguishes transient storage
 * unavailability from confirmed revocation, verifies terminal cleanup before returning
 * `Result.success()`, and promotes successor one-shot demand safely on terminal completion.
 */
class ExactOutboxWakeWorker(
    appContext: Context,
    params: WorkerParameters,
    private val storeOwner: ExactBackgroundStoreOwnerWake,
    private val coordinator: ExactBackgroundCoordinator,
) : CoroutineWorker(appContext, params) {
    override suspend fun doWork(): Result {
        val taskId = inputData.getString(KEY_TASK_ID) ?: return Result.failure()
        val accountId = inputData.getString(KEY_ACCOUNT_ID) ?: return Result.failure()
        val expectedEpoch = inputData.getLong(KEY_ACCOUNT_EPOCH, 0L)
        val expectedToken = inputData.getLong(KEY_REGISTRATION_TOKEN, 0L)
        val isOneShot = inputData.getBoolean(KEY_ONE_SHOT, false)
        val expectedNetwork = inputData.getString(KEY_NETWORK)?.let { wire ->
            ExactBackgroundNetworkMode.values().firstOrNull { it.wire == wire }
        }
        val expectedCharging = if (inputData.keyValueMap.containsKey(KEY_CHARGING)) {
            inputData.getBoolean(KEY_CHARGING, false)
        } else {
            null
        }
        val expectedSpec = inputData.getString(KEY_PERIODIC_SPEC)

        val attempt = when (
            val admission = coordinator.beginAttempt(
                taskId = taskId,
                accountId = accountId,
                expectedEpoch = expectedEpoch,
                expectedToken = expectedToken,
                isOneShot = isOneShot,
                expectedNetwork = expectedNetwork,
                expectedCharging = expectedCharging,
                expectedSpec = expectedSpec,
                workId = id.toString(),
            )
        ) {
            ExactBackgroundCoordinator.AttemptAdmission.Rejected -> return Result.failure()
            ExactBackgroundCoordinator.AttemptAdmission.Busy -> return Result.retry()
            ExactBackgroundCoordinator.AttemptAdmission.Settled -> return Result.success()
            is ExactBackgroundCoordinator.AttemptAdmission.Admitted -> admission.attempt
        }

        val authority = ExactBackgroundWakeAuthority(
            taskId, accountId, expectedEpoch, expectedToken, coordinator, attempt,
        )
        var completion = ExactBackgroundCoordinator.AttemptCompletion.FAILED
        var finished = false
        return try {
            val outcome = storeOwner.drainOutbox(authority)
            val chosenResult = when (authority.status()) {
                ExactBackgroundCoordinator.AttemptStatus.REVOKED -> {
                    completion = ExactBackgroundCoordinator.AttemptCompletion.REVOKED
                    Result.success()
                }
                ExactBackgroundCoordinator.AttemptStatus.UNAVAILABLE -> {
                    completion = ExactBackgroundCoordinator.AttemptCompletion.RETRY
                    Result.retry()
                }
                ExactBackgroundCoordinator.AttemptStatus.CURRENT -> when (outcome) {
                    ExactWakeOutcome.DRAINED -> {
                        completion = ExactBackgroundCoordinator.AttemptCompletion.DRAINED
                        Result.success()
                    }
                    ExactWakeOutcome.BUDGET_EXHAUSTED -> {
                        completion = ExactBackgroundCoordinator.AttemptCompletion.RETRY
                        Result.retry()
                    }
                    ExactWakeOutcome.UNKNOWN -> {
                        authority.claim {
                            storeOwner.recordInterruptedUnknown(taskId, accountId, "interrupted")
                        }
                        completion = ExactBackgroundCoordinator.AttemptCompletion.RETRY
                        Result.retry()
                    }
                }
            }
            finished = true
            val settled = try {
                coordinator.finishAttempt(taskId, attempt, completion)
            } catch (error: Throwable) {
                if (error is CancellationException) throw error
                true
            }
            if (!settled && completion == ExactBackgroundCoordinator.AttemptCompletion.DRAINED) {
                Result.retry()
            } else {
                chosenResult
            }
        } catch (cancel: CancellationException) {
            val recorded = authority.claim {
                storeOwner.recordInterruptedUnknown(taskId, accountId, "os-expiration")
                true
            }
            completion = if (recorded == true) {
                ExactBackgroundCoordinator.AttemptCompletion.RETRY
            } else {
                ExactBackgroundCoordinator.AttemptCompletion.REVOKED
            }
            throw cancel
        } finally {
            if (!finished) {
                try {
                    coordinator.finishAttempt(taskId, attempt, completion)
                } catch (error: Throwable) {
                    if (error is CancellationException) throw error
                }
            }
        }
    }

    companion object {
        const val KEY_TASK_ID = "exact.taskId"
        const val KEY_ACCOUNT_ID = "exact.accountId"
        const val KEY_ACCOUNT_EPOCH = "exact.accountEpoch"
        const val KEY_REGISTRATION_TOKEN = "exact.registrationToken"
        const val KEY_ONE_SHOT = "exact.oneShot"
        const val KEY_NETWORK = "exact.network"
        const val KEY_CHARGING = "exact.charging"
        const val KEY_PERIODIC_SPEC = "exact.periodicSpec"

        internal fun epochKey(accountId: String): String = "epoch:$accountId"

        internal fun buildConstraints(
            network: ExactBackgroundNetworkMode,
            charging: Boolean,
        ): Constraints {
            val requiredNetwork = when (network) {
                ExactBackgroundNetworkMode.UNMETERED -> NetworkType.UNMETERED
                ExactBackgroundNetworkMode.ANY -> NetworkType.NOT_REQUIRED
                ExactBackgroundNetworkMode.CONNECTED -> NetworkType.CONNECTED
            }
            return Constraints.Builder()
                .setRequiredNetworkType(requiredNetwork)
                .setRequiresCharging(charging)
                .build()
        }

        internal fun buildOneShotWork(
            taskId: String,
            accountId: String,
            accountEpoch: Long,
            registrationToken: Long,
            minDelayMs: Long,
            network: ExactBackgroundNetworkMode,
            charging: Boolean,
        ): OneTimeWorkRequest {
            val input = Data.Builder()
                .putString(KEY_TASK_ID, taskId)
                .putString(KEY_ACCOUNT_ID, accountId)
                .putLong(KEY_ACCOUNT_EPOCH, accountEpoch)
                .putLong(KEY_REGISTRATION_TOKEN, registrationToken)
                .putBoolean(KEY_ONE_SHOT, true)
                .putString(KEY_NETWORK, network.wire)
                .putBoolean(KEY_CHARGING, charging)
                .build()
            val builder = OneTimeWorkRequestBuilder<ExactOutboxWakeWorker>()
                .setConstraints(buildConstraints(network, charging))
                .setInputData(input)
                .addTag(ExactBackgroundSession.accountTag(accountId))
                .addTag(ExactBackgroundSession.taskTag(taskId))
            if (minDelayMs > 0L) {
                builder.setInitialDelay(minDelayMs, TimeUnit.MILLISECONDS)
            }
            return builder.build()
        }

        internal fun newInstallTag(): String = "exact.bg.install.${UUID.randomUUID()}"

        internal fun buildPeriodicWork(
            taskId: String,
            accountId: String,
            epoch: Long,
            token: Long,
            periodMs: Long,
            spec: ExactBackgroundTaskSpec,
            specString: String,
            repairDelayMs: Long?,
            installTag: String = newInstallTag(),
        ): PeriodicWorkRequest {
            val input = Data.Builder()
                .putString(KEY_TASK_ID, taskId)
                .putString(KEY_ACCOUNT_ID, accountId)
                .putLong(KEY_ACCOUNT_EPOCH, epoch)
                .putLong(KEY_REGISTRATION_TOKEN, token)
                .putBoolean(KEY_ONE_SHOT, false)
                .putString(KEY_NETWORK, spec.network.wire)
                .putBoolean(KEY_CHARGING, spec.charging)
                .putString(KEY_PERIODIC_SPEC, specString)
                .build()
            val builder = PeriodicWorkRequestBuilder<ExactOutboxWakeWorker>(periodMs, TimeUnit.MILLISECONDS)
                .setInitialDelay(periodMs, TimeUnit.MILLISECONDS)
                .setConstraints(buildConstraints(spec.network, spec.charging))
                .setInputData(input)
                .addTag(ExactBackgroundSession.accountTag(accountId))
                .addTag(ExactBackgroundSession.taskTag(taskId))
                .addTag(installTag)
            if (repairDelayMs != null) {
                builder.setInitialDelay(repairDelayMs, TimeUnit.MILLISECONDS)
            }
            return builder.build()
        }
    }
}

/**
 * Builds [ExactOutboxWakeWorker] with the app's store owner and shared [ExactBackgroundCoordinator]
 * so a cold-start wake triggered by WorkManager reaches the store owner.
 */
class ExactOutboxWorkerFactory(
    private val storeOwner: ExactBackgroundStoreOwnerWake,
    private val coordinator: ExactBackgroundCoordinator,
) : WorkerFactory() {
    override fun createWorker(
        appContext: Context,
        workerClassName: String,
        workerParameters: WorkerParameters,
    ): ListenableWorker? =
        if (workerClassName == ExactOutboxWakeWorker::class.java.name) {
            ExactOutboxWakeWorker(appContext, workerParameters, storeOwner, coordinator)
        } else {
            null
        }
}
