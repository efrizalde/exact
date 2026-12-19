package exact.modules.exact_background

import android.content.Context
import android.content.ContextWrapper
import android.content.SharedPreferences
import androidx.lifecycle.LiveData
import androidx.lifecycle.MutableLiveData
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequest
import androidx.work.Operation
import androidx.work.PeriodicWorkRequest
import com.google.common.util.concurrent.ListenableFuture
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.Future
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

/**
 * Verifies Android WorkManager background task semantics (`LLP 1266.003`):
 * - `queryAvailability` reports `SYSTEM_RELAUNCH` with WorkManager's 900,000 ms floor.
 * - `registerSync` sets initial delay, enforces idempotency on repeat launches, restores prior
 *   durable state on failed enqueue, and waits through interrupts.
 * - `requestSync` preserves the earliest due time, supports `network: ANY`, keeps in-flight state
 *   strictly in memory on the app-owned coordinator (so process death clears it by construction),
 *   isolates successor demand per account, and keeps successor keys durable until enqueue succeeds.
 * - `cancelAccountSchedules` bumps durable `accountPartitionEpoch` before canceling tagged work.
 * - Scene `destroy()` releases ONLY that scene's call lease (throwing on later calls including
 *   `cancelAccountSchedules`) and NEVER cancels app-owned WorkManager schedules.
 */
@RunWith(RobolectricTestRunner::class)
class ExactBackgroundOwnershipTest {
    private class Scheduler : ExactWorkScheduler {
        val periodic = LinkedHashMap<String, PeriodicWorkRequest>()
        val oneShot = LinkedHashMap<String, OneTimeWorkRequest>()
        val periodicEnqueueCount = LinkedHashMap<String, Int>()
        val canceledNames = ArrayList<String>()
        val canceledTags = ArrayList<String>()
        var failNextEnqueue = false
        var beforeFailing: () -> Unit = {}
        var beforeCancel: (String) -> Unit = {}
        var failCancelName: String? = null
        var lookupUnavailable = false
        var onLookup: () -> Unit = {}

        override fun isWorkInstalled(name: String, workId: String): Boolean? {
            val hook = onLookup
            onLookup = {}
            hook()
            if (lookupUnavailable) return null
            return periodic[name]?.let { it.id.toString() == workId || workId in it.tags } == true ||
                oneShot[name]?.let { it.id.toString() == workId || workId in it.tags } == true
        }

        override fun enqueueUniquePeriodicWork(name: String, policy: ExistingPeriodicWorkPolicy, work: PeriodicWorkRequest) {
            if (failNextEnqueue) {
                failNextEnqueue = false
                beforeFailing()
                throw IllegalStateException("enqueue failed")
            }
            periodic[name] = work
            periodicEnqueueCount[name] = (periodicEnqueueCount[name] ?: 0) + 1
        }

        override fun enqueueUniqueOneTimeWork(name: String, policy: ExistingWorkPolicy, work: OneTimeWorkRequest) {
            if (failNextEnqueue) {
                failNextEnqueue = false
                beforeFailing()
                throw IllegalStateException("enqueue failed")
            }
            oneShot[name] = work
        }

        override fun cancelUniqueWork(name: String) {
            beforeCancel(name)
            if (failCancelName == name) {
                failCancelName = null
                throw IllegalStateException("cancel failed")
            }
            canceledNames += name
            periodic.remove(name)
            oneShot.remove(name)
        }

        override fun cancelAllWorkByTag(tag: String) {
            canceledTags += tag
            periodic.entries.removeAll { tag in it.value.tags }
            oneShot.entries.removeAll { tag in it.value.tags }
        }
    }

    private val app = RuntimeEnvironment.getApplication()
    private val owners = app.getSharedPreferences(ExactBackgroundSession.OWNERS_PREFS, Context.MODE_PRIVATE)

    private fun request(taskId: String, accountId: String = "acct") =
        ExactBackgroundSyncRequest(taskId, accountId, 60_000L)

    @Test
    fun availabilityReportsSystemRelaunchAndFifteenMinuteFloor() {
        val coord = ExactBackgroundCoordinator(app, Scheduler())
        val session = ExactBackgroundSession(1L, 1L, coord)
        val availability = session.queryAvailability()
        assertTrue(availability.supported)
        assertEquals(BackgroundLifetime.SYSTEM_RELAUNCH, availability.lifetime)
        assertEquals(PeriodicWorkRequest.MIN_PERIODIC_INTERVAL_MILLIS, availability.minRecurringIntervalMs)
        assertNull(availability.reason)
    }

    @Test
    fun registerSyncIsIdempotentEnforcesInitialDelayAndSurvivesSceneDestroy() {
        val scheduler = Scheduler()
        val coord = ExactBackgroundCoordinator(app, scheduler)
        val first = ExactBackgroundSession(1L, 1L, coord)
        val second = ExactBackgroundSession(2L, 1L, coord)

        first.registerSync(request("telemetry", "acct-a"))
        val workName = ExactBackgroundSession.uniquePeriodicWorkName("telemetry")
        val firstWork = scheduler.periodic.getValue(workName)
        assertEquals(PeriodicWorkRequest.MIN_PERIODIC_INTERVAL_MILLIS, firstWork.workSpec.initialDelay)
        assertEquals(1, scheduler.periodicEnqueueCount[workName])

        // Idempotent repeat does not re-enqueue or postpone eligibility.
        second.registerSync(request("telemetry", "acct-a"))
        assertEquals(1, scheduler.periodicEnqueueCount[workName])

        // Failed replacement restores the prior account cleanly.
        scheduler.failNextEnqueue = true
        assertThrows(IllegalStateException::class.java) { second.registerSync(request("telemetry", "acct-b")) }
        assertEquals("a failed enqueue took ownership", "acct-a", owners.getString("account:$workName", null))

        // Scene teardown releases ONLY first's call lease and NEVER cancels app-owned work.
        first.destroy()
        assertThrows(IllegalStateException::class.java) { first.registerSync(request("other", "acct-a")) }
        assertThrows(IllegalStateException::class.java) { first.cancelAccountSchedules("acct-a") }
        assertNotNull("scene destroy canceled app-owned work", scheduler.periodic[workName])
        assertTrue("scene destroy issued work cancel", scheduler.canceledNames.isEmpty())
        assertTrue("scene destroy canceled tags", scheduler.canceledTags.isEmpty())

        assertTrue(second.unregisterSync("telemetry"))
        assertNull(scheduler.periodic[workName])
        assertNull(owners.getString("account:$workName", null))
    }

    @Test
    fun aFailedSuccessorEnqueuePreservesDurableSuccessorDemand() {
        val now = AtomicLong(200_000L)
        val scheduler = Scheduler()
        val coord = ExactBackgroundCoordinator(app, scheduler) { now.get() }
        coord.markInFlight("outbox-retry", "acct-a", 0L)
        coord.requestSync(ExactBackgroundOneShotRequest("outbox-retry", "acct-a", minDelayMs = 1_000L))
        assertTrue(owners.getBoolean(coord.successorFlagKey("outbox-retry"), false))

        var flagAtEnqueueEntry = false
        scheduler.beforeFailing = {
            flagAtEnqueueEntry = owners.getBoolean(coord.successorFlagKey("outbox-retry"), false)
        }
        scheduler.failNextEnqueue = true
        assertThrows(IllegalStateException::class.java) {
            coord.clearInFlightAndPromoteSuccessor("outbox-retry", "acct-a", 0L, succeeded = true)
        }
        assertTrue("failed follow-up enqueue dropped durable successor demand", flagAtEnqueueEntry && owners.getBoolean(coord.successorFlagKey("outbox-retry"), false))

        // Retry promotion once WorkManager accepts the enqueue -> durable successor flag is cleared
        // and promoted one-shot metadata is recorded so later requests keep the earliest due time.
        coord.clearInFlightAndPromoteSuccessor("outbox-retry", "acct-a", 0L, succeeded = true)
        assertFalse(owners.getBoolean(coord.successorFlagKey("outbox-retry"), false))
        assertNotNull(scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("outbox-retry")])
        coord.requestSync(ExactBackgroundOneShotRequest("outbox-retry", "acct-a", minDelayMs = 3_600_000L))
        assertEquals(1_000L, scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("outbox-retry")]?.workSpec?.initialDelay)
        assertTrue(coord.unregisterSync("outbox-retry"))
    }

    @Test
    fun requestSyncPreservesEarliestDueSupportsNetworkAnyAndClearsInFlightOnProcessRestart() {
        val now = AtomicLong(100_000L)
        val scheduler = Scheduler()
        val decls = mapOf(
            "outbox" to ExactBackgroundTaskSpec("outbox", ExactBackgroundNetworkMode.CONNECTED),
            "offline" to ExactBackgroundTaskSpec("offline", ExactBackgroundNetworkMode.ANY),
        )
        val coord = ExactBackgroundCoordinator(app, scheduler, decls) { now.get() }
        val session = ExactBackgroundSession(3L, 1L, coord)

        // Undeclared task is refused when declaration table is installed.
        assertThrows(IllegalArgumentException::class.java) { session.requestSync(ExactBackgroundOneShotRequest("unknown", "acct-a", 0L)) }

        // NetworkMode.ANY maps to NetworkType.NOT_REQUIRED.
        session.requestSync(ExactBackgroundOneShotRequest("offline", "acct-a", 0L))
        val offlineWork = scheduler.oneShot.getValue(ExactBackgroundSession.uniqueOneShotWorkName("offline"))
        assertEquals(NetworkType.NOT_REQUIRED, offlineWork.workSpec.constraints.requiredNetworkType)
        assertTrue(session.unregisterSync("offline"))

        // Later longer delay must NOT postpone an earlier pending one-shot (even if clock advances during lookup).
        session.requestSync(ExactBackgroundOneShotRequest("outbox", "acct-a", minDelayMs = 5_000L))
        session.requestSync(ExactBackgroundOneShotRequest("outbox", "acct-a", minDelayMs = 60_000L))
        val name = ExactBackgroundSession.uniqueOneShotWorkName("outbox")
        assertEquals(5_000L, scheduler.oneShot.getValue(name).workSpec.initialDelay)
        scheduler.onLookup = { now.addAndGet(4_000L) }
        session.requestSync(ExactBackgroundOneShotRequest("outbox", "acct-a", minDelayMs = 60_000L))
        assertEquals(1_000L, scheduler.oneShot.getValue(name).workSpec.initialDelay)
        scheduler.onLookup = { now.addAndGet(2_000L) }
        session.requestSync(ExactBackgroundOneShotRequest("outbox", "acct-a", minDelayMs = 60_000L))
        assertEquals(0L, scheduler.oneShot.getValue(name).workSpec.initialDelay)

        // In-flight state lives strictly in memory on coordinator: process death creates a fresh
        // coordinator where in-flight is clear by construction (no stale disk flag!).
        coord.markInFlight("outbox", "acct-a", 0L)
        session.requestSync(ExactBackgroundOneShotRequest("outbox", "acct-a", minDelayMs = 2_000L))
        assertTrue(owners.getBoolean(coord.successorFlagKey("outbox"), false))

        // Account B request while account A is in-flight is NOT folded into account A's successor.
        session.requestSync(ExactBackgroundOneShotRequest("outbox", "acct-b", minDelayMs = 1_000L))
        assertEquals(1_000L, scheduler.oneShot.getValue(name).workSpec.initialDelay)

        // Simulate process death & restart: fresh coordinator has empty inFlightTasks.
        val restarted = ExactBackgroundCoordinator(app, scheduler, decls) { now.get() }
        assertFalse(restarted.isInFlight("outbox"))
        restarted.requestSync(ExactBackgroundOneShotRequest("outbox", "acct-a", minDelayMs = 0L))
        assertEquals(0L, scheduler.oneShot.getValue(name).workSpec.initialDelay)
        assertTrue(restarted.unregisterSync("outbox"))
    }

    @Test
    fun signOutBumpsDurableAccountPartitionEpochAndCancelsAccountTag() {
        val scheduler = Scheduler()
        val coord = ExactBackgroundCoordinator(app, scheduler)
        val session = ExactBackgroundSession(4L, 1L, coord)
        assertEquals(0L, session.accountPartitionEpoch("acct-z"))

        session.registerSync(request("sync-z", "acct-z"))
        session.registerSync(request("sync-keep", "acct-other"))

        val removed = session.cancelAccountSchedules("acct-z")
        assertEquals(1, removed)
        assertEquals(1L, session.accountPartitionEpoch("acct-z"))
        assertFalse(coord.isEpochCurrent("acct-z", 0L))
        assertTrue(coord.isEpochCurrent("acct-z", 1L))
        assertTrue(ExactBackgroundSession.accountTag("acct-z") in scheduler.canceledTags)
        assertNotNull(scheduler.periodic[ExactBackgroundSession.uniquePeriodicWorkName("sync-keep")])
    }

    private class PendingOperation(
        val done: CompletableFuture<Operation.State.SUCCESS> = CompletableFuture(),
        val enteredGet: CountDownLatch = CountDownLatch(1),
        val interruptSeen: CountDownLatch = CountDownLatch(1),
    ) : Operation {
        private val result = object :
            ListenableFuture<Operation.State.SUCCESS>,
            Future<Operation.State.SUCCESS> by done {
            override fun get(): Operation.State.SUCCESS {
                enteredGet.countDown()
                try {
                    return done.get()
                } catch (stop: InterruptedException) {
                    interruptSeen.countDown()
                    throw stop
                }
            }

            override fun addListener(listener: Runnable, executor: Executor) {
                done.whenComplete { _, _ -> executor.execute(listener) }
            }
        }

        override fun getState(): LiveData<Operation.State> = MutableLiveData()
        override fun getResult(): ListenableFuture<Operation.State.SUCCESS> = result
    }

    @Test
    fun anInterruptedEnqueueThatSucceedsKeepsStateAndRestoresInterruptFlag() {
        val operation = PendingOperation()
        val scheduler = object : ExactWorkScheduler by Scheduler() {
            var enqueueing = false
            override fun enqueueUniquePeriodicWork(name: String, policy: ExistingPeriodicWorkPolicy, work: PeriodicWorkRequest) {
                if (enqueueing) awaitResult(operation)
            }
        }
        val coord = ExactBackgroundCoordinator(app, scheduler)
        val session = ExactBackgroundSession(5L, 1L, coord)
        scheduler.enqueueing = true
        val failure = AtomicReference<Throwable>()
        val stillInterrupted = AtomicBoolean(false)
        val worker = Thread {
            try {
                session.registerSync(request("w", "acct-w"))
            } catch (error: Throwable) {
                failure.set(error)
            }
            stillInterrupted.set(Thread.currentThread().isInterrupted)
        }.apply { start() }
        assertTrue("the worker did not reach get()", operation.enteredGet.await(5, TimeUnit.SECONDS))
        worker.interrupt()
        assertTrue("the interrupt did not reach get()", operation.interruptSeen.await(5, TimeUnit.SECONDS))
        operation.done.complete(Operation.SUCCESS)
        worker.join(5_000)

        assertNull("interrupted enqueue reported failure", failure.get())
        assertTrue("interrupt status was swallowed", stillInterrupted.get())
        assertEquals("acct-w", owners.getString("account:${ExactBackgroundSession.uniquePeriodicWorkName("w")}", null))
    }

    private class FlakyPreferences : SharedPreferences {
        val inMemory = LinkedHashMap<String, Any>()
        val durable = LinkedHashMap<String, Any>()
        var failCommits = false
        var failNext = 0

        override fun getAll(): Map<String, *> = LinkedHashMap(inMemory)
        override fun getString(key: String, defValue: String?): String? = inMemory[key] as? String ?: defValue
        override fun getStringSet(key: String, defValues: Set<String>?): Set<String>? = defValues
        override fun getInt(key: String, defValue: Int) = inMemory[key] as? Int ?: defValue
        override fun getLong(key: String, defValue: Long) = inMemory[key] as? Long ?: defValue
        override fun getFloat(key: String, defValue: Float) = defValue
        override fun getBoolean(key: String, defValue: Boolean) = inMemory[key] as? Boolean ?: defValue
        override fun contains(key: String) = key in inMemory

        override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
            val puts = LinkedHashMap<String, Any>()
            val removes = LinkedHashSet<String>()
            override fun putString(key: String, value: String?) = apply {
                if (value == null) removes += key else puts[key] = value
            }
            override fun putStringSet(key: String, values: Set<String>?) = this
            override fun putInt(key: String, value: Int) = apply { puts[key] = value }
            override fun putLong(key: String, value: Long) = apply { puts[key] = value }
            override fun putFloat(key: String, value: Float) = this
            override fun putBoolean(key: String, value: Boolean) = apply { puts[key] = value }
            override fun remove(key: String) = apply { removes += key }
            override fun clear() = this
            override fun commit(): Boolean {
                removes.forEach { inMemory.remove(it) }
                inMemory.putAll(puts)
                if (failCommits) return false
                if (failNext > 0) {
                    failNext -= 1
                    return false
                }
                removes.forEach { durable.remove(it) }
                durable.putAll(puts)
                return true
            }
            override fun apply() { commit() }
        }
        override fun registerOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener) {}
        override fun unregisterOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener) {}
    }

    @Test
    fun aRollbackThatCannotBeCommittedIsReportedAndRetriedBeforeNextWrite() {
        val prefs = FlakyPreferences()
        val context = object : ContextWrapper(app) {
            override fun getSharedPreferences(name: String, mode: Int): SharedPreferences = prefs
        }
        val failRollback = AtomicBoolean(false)
        val baseScheduler = Scheduler()
        val scheduler = object : ExactWorkScheduler by baseScheduler {
            override fun enqueueUniquePeriodicWork(name: String, policy: ExistingPeriodicWorkPolicy, work: PeriodicWorkRequest) {
                if (failRollback.getAndSet(false)) {
                    prefs.failCommits = true
                    throw IllegalStateException("enqueue failed")
                }
                baseScheduler.enqueueUniquePeriodicWork(name, policy, work)
            }
        }
        val fixedClock = AtomicLong(100_000L)
        val coord = ExactBackgroundCoordinator(context, scheduler, clockMs = { fixedClock.get() })
        val session = ExactBackgroundSession(6L, 1L, coord)
        session.registerSync(request("r", "acct-1"))

        failRollback.set(true)
        val error = assertThrows(IllegalStateException::class.java) { session.registerSync(request("r", "acct-2")) }
        assertTrue("a failed rollback went unreported", error.message.orEmpty().contains("prior state was not restored"))
        assertEquals("enqueue failed", error.cause?.message)

        prefs.failCommits = false
        session.registerSync(request("s", "acct-1"))
        assertEquals("acct-1", prefs.durable["account:${ExactBackgroundSession.uniquePeriodicWorkName("r")}"])

        // Task-scoped restore, workId-bound cleanup retry, and successor protection:
        // rollback failure on task A does NOT revoke or block unrelated one-shot B; failed terminal
        // cleanup blocks successor promotion until cleanup commits and never consumes a fresh successor.
        coord.requestSync(ExactBackgroundOneShotRequest("task-b", "acct-1", minDelayMs = 0L))
        val tokenB = prefs.getLong(coord.tokenKey("task-b"), -1L)
        val w1B = baseScheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("task-b")]!!.id.toString()
        val admittedB = coord.beginAttempt("task-b", "acct-1", 0L, tokenB, isOneShot = true, workId = w1B) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        coord.requestSync(ExactBackgroundOneShotRequest("task-b", "acct-1", minDelayMs = 60_000L))
        failRollback.set(true)
        assertThrows(IllegalStateException::class.java) { session.registerSync(request("r", "acct-3")) }
        assertEquals(ExactBackgroundCoordinator.AttemptStatus.CURRENT, coord.checkAttemptStatus("task-b", admittedB.attempt))
        assertEquals("ok", coord.admitClaim("task-b", admittedB.attempt) { "ok" })
        assertFalse(coord.finishAttempt("task-b", admittedB.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED))
        // Reconcile while cleanup commit still fails must NOT promote successor!
        coord.reconcilePendingSuccessors()
        assertTrue(prefs.getBoolean(coord.successorFlagKey("task-b"), false))
        prefs.failCommits = false
        // Stale replaced W0 entering before W1's cleanup retry MUST be Rejected without discarding W1's cleanup!
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Rejected, coord.beginAttempt("task-b", "acct-1", 0L, tokenB, isOneShot = true, workId = "stale-w0"))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Settled, coord.beginAttempt("task-b", "acct-1", 0L, tokenB, isOneShot = true, workId = w1B))
        assertFalse(prefs.getBoolean(coord.successorFlagKey("task-b"), false))
        assertNull(prefs.getString(coord.successorPredWorkIdKey("task-b"), null))
        // Fresh successor with distinct real workId W2 MUST be admitted, never falsely Settled.
        val w2B = baseScheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("task-b")]!!.id.toString()
        val freshSuccAdmitted = coord.beginAttempt("task-b", "acct-1", 0L, tokenB, isOneShot = true, workId = w2B) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        coord.finishAttempt("task-b", freshSuccAdmitted.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)

        // Late cleanup retry race: reconcile flushes W1 cleanup & promotes W2 (1h, same token) BEFORE
        // W1 enters beginAttempt -> W1 MUST be Rejected and leave W2's 1h due time intact; W2 drains once.
        coord.requestSync(ExactBackgroundOneShotRequest("task-b2", "acct-1", minDelayMs = 0L))
        val tokenB2 = prefs.getLong(coord.tokenKey("task-b2"), -1L)
        val w1B2 = baseScheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("task-b2")]!!.id.toString()
        val admittedB2 = coord.beginAttempt("task-b2", "acct-1", 0L, tokenB2, isOneShot = true, workId = w1B2) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        coord.requestSync(ExactBackgroundOneShotRequest("task-b2", "acct-1", minDelayMs = 3_600_000L))
        prefs.failCommits = true
        assertFalse(coord.finishAttempt("task-b2", admittedB2.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED))
        prefs.failCommits = false
        coord.reconcilePendingSuccessors()
        assertFalse(prefs.getBoolean(coord.successorFlagKey("task-b2"), false))
        val w2B2Work = baseScheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("task-b2")]!!
        assertEquals(3_600_000L, w2B2Work.workSpec.initialDelay)
        val w2B2Due = prefs.getLong(coord.oneShotDueKey("task-b2"), -1L)
        assertEquals(fixedClock.get() + 3_600_000L, w2B2Due)
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Rejected, coord.beginAttempt("task-b2", "acct-1", 0L, tokenB2, isOneShot = true, workId = w1B2))
        assertEquals(w2B2Due, prefs.getLong(coord.oneShotDueKey("task-b2"), -1L))
        val adW2B2 = coord.beginAttempt("task-b2", "acct-1", 0L, tokenB2, isOneShot = true, workId = w2B2Work.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        coord.finishAttempt("task-b2", adW2B2.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertNull(prefs.getString(coord.oneShotAccountKey("task-b2"), null))

        // Sign-out of acct-1 after a failed acct-3 takeover rollback MUST wipe rejected acct-3 keys.
        failRollback.set(true)
        assertThrows(IllegalStateException::class.java) { session.registerSync(request("r", "acct-3")) }
        prefs.failCommits = false
        coord.cancelAccountSchedules("acct-1")
        assertNull(prefs.getString("account:${ExactBackgroundSession.uniquePeriodicWorkName("r")}", null))

        // Rejected cross-account one-shot takeover whose rollback fails (A owns BOTH periodic + 1m one-shot):
        // (a) fresh coordinator reconcile does NOT enqueue B and restores A;
        // (b) A requesting 1h before any callback preserves A's periodic schedule, token, and 1m deadline;
        // (c) B registering before any callback succeeds and A's old one-shot is rejected;
        // (d) explicit 1h request from B excludes rejected 0ms proposal from coalescing;
        // (e) accepted B takeover (installed in scheduler.oneShot while A's periodic survives) resolves to B
        //     under BOTH callback orders (A periodic first AND B one-shot first), canceling A's periodic work;
        // (f) rejected periodic takeover + failed rollback under strict declarations restores A on reconcile.
        val takeSched = Scheduler()
        val takePrefs = FlakyPreferences()
        val takeCtx = object : ContextWrapper(app) {
            override fun getSharedPreferences(name: String, mode: Int): SharedPreferences = takePrefs
        }
        val takeClock = AtomicLong(1_000_000L)
        val takeCoord = ExactBackgroundCoordinator(takeCtx, takeSched, clockMs = { takeClock.get() })
        takeCoord.registerSync(request("take", "acct-a"))
        takeCoord.requestSync(ExactBackgroundOneShotRequest("take", "acct-a", minDelayMs = 60_000L))
        val origAPerWork = takeSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("take")]!!
        val origAWork = takeSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("take")]!!
        val origAToken = origAWork.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        takeSched.failNextEnqueue = true
        takeSched.beforeFailing = { takePrefs.failCommits = true }
        assertThrows(IllegalStateException::class.java) {
            takeCoord.requestSync(ExactBackgroundOneShotRequest("take", "acct-b", minDelayMs = 0L))
        }
        takeSched.beforeFailing = {}
        takePrefs.failCommits = false

        fun clonePrefs(src: FlakyPreferences) = FlakyPreferences().apply {
            inMemory.putAll(src.durable); durable.putAll(src.durable)
        }
        fun ctxFor(p: SharedPreferences) = object : ContextWrapper(app) {
            override fun getSharedPreferences(name: String, mode: Int): SharedPreferences = p
        }
        fun cloneSched(src: Scheduler) = Scheduler().apply {
            periodic.putAll(src.periodic); oneShot.putAll(src.oneShot)
        }
        fun coordFor(
            p: SharedPreferences,
            s: ExactWorkScheduler,
            d: Map<String, ExactBackgroundTaskSpec> = emptyMap(),
        ) = ExactBackgroundCoordinator(ctxFor(p), s, d, d.isNotEmpty(), { takeClock.get() })
        fun failConfirmOneShot(p: FlakyPreferences, s: Scheduler) = object : ExactWorkScheduler by s {
            override fun enqueueUniqueOneTimeWork(name: String, policy: ExistingWorkPolicy, work: OneTimeWorkRequest) {
                s.enqueueUniqueOneTimeWork(name, policy, work)
                p.failNext = 1
            }
        }
        fun failConfirmPeriodic(p: FlakyPreferences, s: Scheduler) = object : ExactWorkScheduler by s {
            override fun enqueueUniquePeriodicWork(name: String, policy: ExistingPeriodicWorkPolicy, work: PeriodicWorkRequest) {
                s.enqueueUniquePeriodicWork(name, policy, work)
                p.failNext = 1
            }
        }

        // (a) Reconcile restores A with zero B enqueue, and A remains admissible.
        val restartPrefsA = clonePrefs(takePrefs)
        val restartSchedA = cloneSched(takeSched)
        val restartCoordA = coordFor(restartPrefsA, restartSchedA)
        restartCoordA.reconcilePendingSuccessors()
        assertEquals(origAWork.id, restartSchedA.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("take")]?.id)
        assertTrue(restartCoordA.beginAttempt("take", "acct-a", 0L, origAToken, isOneShot = true, workId = origAWork.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        assertEquals("acct-a", restartPrefsA.getString(restartCoordA.oneShotAccountKey("take"), null))

        // (b) A calling requestSync(1h) before any callback preserves A's periodic schedule, token, and 1m deadline.
        val schedACall = cloneSched(takeSched)
        val coordACall = coordFor(clonePrefs(takePrefs), schedACall)
        coordACall.requestSync(ExactBackgroundOneShotRequest("take", "acct-a", minDelayMs = 3_600_000L))
        assertEquals(60_000L, schedACall.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("take")]?.workSpec?.initialDelay)
        assertTrue(coordACall.beginAttempt("take", "acct-a", 0L, origAToken, isOneShot = false, workId = origAPerWork.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)

        // (c) B calling registerSync before any callback takes over cleanly; A's old one-shot is rejected.
        val coordBCall = coordFor(clonePrefs(takePrefs), cloneSched(takeSched))
        coordBCall.registerSync(request("take", "acct-b"))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Rejected, coordBCall.beginAttempt("take", "acct-a", 0L, origAToken, isOneShot = true, workId = origAWork.id.toString()))

        // (d) Explicit 1h B request over quarantined takeover retains full 1h delay (no coalescing with rejected 0ms).
        val restartSchedB = cloneSched(takeSched)
        coordFor(clonePrefs(takePrefs), restartSchedB).requestSync(ExactBackgroundOneShotRequest("take", "acct-b", minDelayMs = 3_600_000L))
        assertEquals(3_600_000L, restartSchedB.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("take")]?.workSpec?.initialDelay)

        // (e) Accepted B takeover (installed in oneShot while A's periodic still exists):
        //     BOTH callback orders (A periodic first AND B one-shot first) reject A and admit B!
        val acceptedBToken = takePrefs.durable[takeCoord.tokenKey("take")] as Long
        val acceptedBWork = ExactOutboxWakeWorker.buildOneShotWork("take", "acct-b", 0L, acceptedBToken, 60_000L, ExactBackgroundNetworkMode.CONNECTED, false)
        val acceptedPrefsBase = clonePrefs(takePrefs).apply {
            inMemory[takeCoord.pendingTakeoverWorkIdKey("take")] = acceptedBWork.id.toString()
            durable[takeCoord.pendingTakeoverWorkIdKey("take")] = acceptedBWork.id.toString()
        }
        val acceptedSchedBase = cloneSched(takeSched).apply {
            oneShot[ExactBackgroundSession.uniqueOneShotWorkName("take")] = acceptedBWork
        }
        // Order 1: A's surviving periodic callback arrives first -> MUST be rejected, B still admitted.
        val sOrder1 = cloneSched(acceptedSchedBase)
        val cOrder1 = coordFor(clonePrefs(acceptedPrefsBase), sOrder1)
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Rejected, cOrder1.beginAttempt("take", "acct-a", 0L, origAToken, isOneShot = false, workId = origAPerWork.id.toString()))
        assertTrue(ExactBackgroundSession.uniquePeriodicWorkName("take") in sOrder1.canceledNames)
        assertTrue(cOrder1.beginAttempt("take", "acct-b", 0L, acceptedBToken, isOneShot = true, workId = acceptedBWork.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        // Order 2: B's one-shot callback arrives first -> admitted, A's periodic canceled and rejected.
        val cOrder2 = coordFor(clonePrefs(acceptedPrefsBase), cloneSched(acceptedSchedBase))
        val adBOrder2 = cOrder2.beginAttempt("take", "acct-b", 0L, acceptedBToken, isOneShot = true, workId = acceptedBWork.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        cOrder2.finishAttempt("take", adBOrder2.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Rejected, cOrder2.beginAttempt("take", "acct-a", 0L, origAToken, isOneShot = false, workId = origAPerWork.id.toString()))

        // (f) Rejected periodic takeover + failed rollback under strict declarations restores A on reconcile;
        //     also failing recovery + rollback of rejected B takeover (`failNext = 2`) then signing out B
        //     preserves nested A's periodic + one-shot jobs & token (including across temporary lookup outage)!
        val qSignOutPrefs = clonePrefs(takePrefs)
        val qSignOutSched = cloneSched(takeSched)
        val qSignOutCoord = coordFor(qSignOutPrefs, qSignOutSched)
        qSignOutPrefs.failNext = 2
        qSignOutCoord.reconcilePendingSuccessors()
        qSignOutCoord.cancelAccountSchedules("acct-b")
        qSignOutCoord.reconcilePendingSuccessors()
        assertEquals(origAPerWork.id, qSignOutSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("take")]?.id)
        assertEquals(origAWork.id, qSignOutSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("take")]?.id)
        val qPerAd = qSignOutCoord.beginAttempt("take", "acct-a", 0L, origAToken, isOneShot = false, workId = origAPerWork.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        qSignOutCoord.finishAttempt("take", qPerAd.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertTrue(qSignOutCoord.beginAttempt("take", "acct-a", 0L, origAToken, isOneShot = true, workId = origAWork.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        // Fresh one-shot (pendingOneShot without pendingTakeover) stays Busy on repeated cold/reconcile-first admission while failCommits=true!
        val freshOsPrefs = FlakyPreferences()
        val freshOsSched = Scheduler()
        coordFor(freshOsPrefs, failConfirmOneShot(freshOsPrefs, freshOsSched))
            .requestSync(ExactBackgroundOneShotRequest("fresh1", "acct-a", minDelayMs = 0L))
        val freshW1 = freshOsSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("fresh1")]!!
        val freshTok = freshW1.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        val freshColdPrefs = clonePrefs(freshOsPrefs).apply { failCommits = true }
        val freshColdCoord = coordFor(freshColdPrefs, cloneSched(freshOsSched))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, freshColdCoord.beginAttempt("fresh1", "acct-a", 0L, freshTok, isOneShot = true, workId = freshW1.id.toString()))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, freshColdCoord.beginAttempt("fresh1", "acct-a", 0L, freshTok, isOneShot = true, workId = freshW1.id.toString()))
        freshColdPrefs.failCommits = false
        assertTrue(freshColdCoord.beginAttempt("fresh1", "acct-a", 0L, freshTok, isOneShot = true, workId = freshW1.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        assertNull(freshColdPrefs.durable[freshColdCoord.pendingOneShotKey("fresh1")])
        val freshRecPrefs = clonePrefs(freshOsPrefs).apply { failCommits = true }
        val freshRecCoord = coordFor(freshRecPrefs, cloneSched(freshOsSched))
        freshRecCoord.reconcilePendingSuccessors()
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, freshRecCoord.beginAttempt("fresh1", "acct-a", 0L, freshTok, isOneShot = true, workId = freshW1.id.toString()))
        freshRecPrefs.failCommits = false
        assertTrue(freshRecCoord.beginAttempt("fresh1", "acct-a", 0L, freshTok, isOneShot = true, workId = freshW1.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        assertNull(freshRecPrefs.durable[freshRecCoord.pendingOneShotKey("fresh1")])
        val perTakePrefs = FlakyPreferences()
        val perTakeSched = Scheduler()
        val perDecls = mapOf("pt" to ExactBackgroundTaskSpec("pt", ExactBackgroundNetworkMode.CONNECTED, false))
        val perTakeCoord = coordFor(perTakePrefs, perTakeSched, perDecls)
        perTakeCoord.registerSync(request("pt", "acct-a"))
        val origPt = perTakeSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("pt")]!!
        val origPtToken = origPt.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        val origPtSpec = origPt.workSpec.input.getString(ExactOutboxWakeWorker.KEY_PERIODIC_SPEC)
        perTakeSched.failNextEnqueue = true
        perTakeSched.beforeFailing = { perTakePrefs.failCommits = true }
        assertThrows(IllegalStateException::class.java) { perTakeCoord.registerSync(request("pt", "acct-b")) }
        perTakeSched.beforeFailing = {}
        perTakePrefs.failCommits = false
        val ptRestartCoord = coordFor(clonePrefs(perTakePrefs), perTakeSched, perDecls)
        ptRestartCoord.reconcilePendingSuccessors()
        ptRestartCoord.reconcilePendingSuccessors()
        assertEquals(origPt.id, perTakeSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("pt")]?.id)
        assertTrue(ptRestartCoord.beginAttempt("pt", "acct-a", 0L, origPtToken, isOneShot = false, expectedNetwork = ExactBackgroundNetworkMode.CONNECTED, expectedCharging = false, expectedSpec = origPtSpec, workId = origPt.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)

        // Installed B takeover whose confirmation commit failed + B signs out while lookupUnavailable=true:
        // when lookup recovers, A repeating registerSync MUST install a real A job (never early-return!).
        val soPrefs = FlakyPreferences()
        val soSched = Scheduler()
        coordFor(soPrefs, soSched, perDecls).registerSync(request("pt", "acct-a"))
        coordFor(soPrefs, failConfirmPeriodic(soPrefs, soSched), perDecls).registerSync(request("pt", "acct-b"))
        val soRestartCoord = coordFor(clonePrefs(soPrefs), soSched, perDecls)
        soSched.lookupUnavailable = true
        soRestartCoord.cancelAccountSchedules("acct-b")
        soSched.lookupUnavailable = false
        soRestartCoord.registerSync(request("pt", "acct-a"))
        val installedA = soSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("pt")]
        assertNotNull(installedA)
        assertEquals("acct-a", installedA?.workSpec?.input?.getString(ExactOutboxWakeWorker.KEY_ACCOUNT_ID))

        // Same-account rejected one-shot deadline change (1h -> 0ms) with failed rollback keeps 1h after restart.
        val samePrefs = FlakyPreferences()
        val sameSched = Scheduler()
        val sameCoord = coordFor(samePrefs, sameSched)
        sameCoord.requestSync(ExactBackgroundOneShotRequest("same", "acct-a", minDelayMs = 3_600_000L))
        val origSame = sameSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("same")]!!
        sameSched.failNextEnqueue = true
        sameSched.beforeFailing = { samePrefs.failCommits = true }
        assertThrows(IllegalStateException::class.java) {
            sameCoord.requestSync(ExactBackgroundOneShotRequest("same", "acct-a", minDelayMs = 0L))
        }
        sameSched.beforeFailing = {}
        samePrefs.failCommits = false
        val sameRestartPrefs = clonePrefs(samePrefs)
        val sameRestartCoord = coordFor(sameRestartPrefs, sameSched)
        sameRestartCoord.reconcilePendingSuccessors()
        assertEquals(origSame.id, sameSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("same")]?.id)
        assertEquals(takeClock.get() + 3_600_000L, sameRestartPrefs.getLong(sameRestartCoord.oneShotDueKey("same"), -1L))

        // Failed sibling periodic cancellation on one-shot takeover survives a failing B registerSync,
        // removes A's obsolete periodic job on reconcile, and preserves a succeeding B periodic job.
        val sibPrefs = FlakyPreferences()
        val sibSched = Scheduler()
        val sibCoord = coordFor(sibPrefs, sibSched)
        sibCoord.registerSync(request("sibc", "acct-a"))
        sibSched.failCancelName = ExactBackgroundSession.uniquePeriodicWorkName("sibc")
        assertThrows(IllegalStateException::class.java) {
            sibCoord.requestSync(ExactBackgroundOneShotRequest("sibc", "acct-b", minDelayMs = 0L))
        }
        assertNotNull(sibSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("sibc")])
        val sibFailPrefs = clonePrefs(sibPrefs)
        val sibFailSched = cloneSched(sibSched)
        sibFailSched.failNextEnqueue = true
        assertThrows(IllegalStateException::class.java) { coordFor(sibFailPrefs, sibFailSched).registerSync(request("sibc", "acct-b")) }
        val sibFailRestart = coordFor(clonePrefs(sibFailPrefs), sibFailSched)
        sibFailRestart.reconcilePendingSuccessors()
        sibFailRestart.reconcilePendingSuccessors()
        assertNull(sibFailSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("sibc")])
        val sibOkPrefs = clonePrefs(sibPrefs)
        val sibOkSched = cloneSched(sibSched)
        coordFor(sibOkPrefs, sibOkSched).registerSync(request("sibc", "acct-b"))
        coordFor(clonePrefs(sibOkPrefs), sibOkSched).reconcilePendingSuccessors()
        assertEquals("acct-b", sibOkSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("sibc")]?.workSpec?.input?.getString(ExactOutboxWakeWorker.KEY_ACCOUNT_ID))

        // Sign-out of installed B one-shot takeover while A was in backoff + lookupUnavailable:
        // once lookup recovers, A's dead retry hold is released so a fresh A request installs real work;
        // whereas a REJECTED B enqueue preserves A's surviving retry workId.
        val osSoPrefs = FlakyPreferences()
        val osSoSched = Scheduler()
        val osSoCoord = ExactBackgroundCoordinator(ctxFor(osSoPrefs), osSoSched, clockMs = { takeClock.get() })
        osSoCoord.requestSync(ExactBackgroundOneShotRequest("osso", "acct-a", minDelayMs = 0L))
        val osSoAWork = osSoSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("osso")]!!
        val osSoATok = osSoAWork.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        val osSoAdA = osSoCoord.beginAttempt("osso", "acct-a", 0L, osSoATok, isOneShot = true, workId = osSoAWork.id.toString())
            as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        osSoCoord.finishAttempt("osso", osSoAdA.attempt, ExactBackgroundCoordinator.AttemptCompletion.RETRY)
        // Branch A: B replaces A1, confirmation commit fails, B signs out during lookupUnavailable -> fresh A installs job;
        // also with surviving periodic A, BOTH reconcile-first AND signed-out-B-callback-first keep identical A ownership
        // (never canceling A!), whereas a CURRENT (non-revoked) B callback still confirms during a lookup outage.
        val osSoInstPrefs = clonePrefs(osSoPrefs)
        val osSoInstSched = cloneSched(osSoSched)
        coordFor(osSoInstPrefs, failConfirmOneShot(osSoInstPrefs, osSoInstSched))
            .requestSync(ExactBackgroundOneShotRequest("osso", "acct-b", minDelayMs = 0L))
        val osSoInstRestart = coordFor(clonePrefs(osSoInstPrefs), osSoInstSched)
        osSoInstSched.lookupUnavailable = true
        osSoInstRestart.cancelAccountSchedules("acct-b")
        osSoInstSched.lookupUnavailable = false
        osSoInstRestart.requestSync(ExactBackgroundOneShotRequest("osso", "acct-a", minDelayMs = 0L))
        val freshAOs = osSoInstSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("osso")]
        assertNotNull(freshAOs)
        assertEquals("acct-a", freshAOs?.workSpec?.input?.getString(ExactOutboxWakeWorker.KEY_ACCOUNT_ID))
        // Surviving periodic A + unconfirmed B one-shot + sign-out B during outage -> both callback orders preserve A!
        val soPerPrefs = FlakyPreferences()
        val soPerSched = Scheduler()
        coordFor(soPerPrefs, soPerSched).registerSync(request("soper", "acct-a"))
        val soPerOrigA = soPerSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("soper")]!!
        val soPerATok = soPerOrigA.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        var soPerCapPrefs: FlakyPreferences? = null
        var soPerCapSched: Scheduler? = null
        soPerSched.beforeCancel = {
            if (soPerCapPrefs == null) {
                soPerCapPrefs = clonePrefs(soPerPrefs)
                soPerCapSched = cloneSched(soPerSched)
            }
        }
        coordFor(soPerPrefs, failConfirmOneShot(soPerPrefs, soPerSched))
            .requestSync(ExactBackgroundOneShotRequest("soper", "acct-b", minDelayMs = 0L))
        assertNotNull(soPerCapSched!!.periodic[ExactBackgroundSession.uniquePeriodicWorkName("soper")])
        val soPerBWork = soPerCapSched!!.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("soper")]!!
        val soPerBTok = soPerBWork.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        // Positive case: current (non-revoked) B callback confirms during lookup outage.
        val curBOutSched = cloneSched(soPerCapSched!!).apply { lookupUnavailable = true }
        assertTrue(coordFor(clonePrefs(soPerCapPrefs!!), curBOutSched).beginAttempt("soper", "acct-b", 0L, soPerBTok, isOneShot = true, workId = soPerBWork.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        // Revoked B signed out during outage: BOTH reconcile-first and B-callback-first restore identical A periodic job!
        val revBasePrefs = clonePrefs(soPerCapPrefs!!)
        val revBaseSched = cloneSched(soPerCapSched!!).apply { lookupUnavailable = true }
        coordFor(revBasePrefs, revBaseSched).cancelAccountSchedules("acct-b")
        revBaseSched.lookupUnavailable = false
        val revRecPrefs = clonePrefs(revBasePrefs)
        val revRecSched = cloneSched(revBaseSched)
        val revRecCoord = coordFor(revRecPrefs, revRecSched)
        revRecCoord.reconcilePendingSuccessors()
        assertEquals(soPerOrigA.id, revRecSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("soper")]?.id)
        assertEquals("acct-a", revRecPrefs.getString("account:${ExactBackgroundSession.uniquePeriodicWorkName("soper")}", null))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Rejected, revRecCoord.beginAttempt("soper", "acct-b", 0L, soPerBTok, isOneShot = true, workId = soPerBWork.id.toString()))
        assertTrue(revRecCoord.beginAttempt("soper", "acct-a", 0L, soPerATok, isOneShot = false, workId = soPerOrigA.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        val revCbPrefs = clonePrefs(revBasePrefs)
        val revCbSched = cloneSched(revBaseSched)
        val revCbCoord = coordFor(revCbPrefs, revCbSched)
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Rejected, revCbCoord.beginAttempt("soper", "acct-b", 0L, soPerBTok, isOneShot = true, workId = soPerBWork.id.toString()))
        assertEquals(soPerOrigA.id, revCbSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("soper")]?.id)
        assertEquals("acct-a", revCbPrefs.getString("account:${ExactBackgroundSession.uniquePeriodicWorkName("soper")}", null))
        assertNull(revCbPrefs.getString(revCbCoord.oneShotAccountKey("soper"), null))
        assertTrue(revCbCoord.beginAttempt("soper", "acct-a", 0L, soPerATok, isOneShot = false, workId = soPerOrigA.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        // Branch B: B's enqueue is rejected while A1 survives -> A1 keeps its ID and retry flag.
        val osSoRejPrefs = clonePrefs(osSoPrefs)
        val osSoRejSched = cloneSched(osSoSched)
        val osSoRejCoord = coordFor(osSoRejPrefs, osSoRejSched)
        osSoRejSched.failNextEnqueue = true
        osSoRejSched.beforeFailing = { osSoRejPrefs.failCommits = true }
        assertThrows(IllegalStateException::class.java) {
            osSoRejCoord.requestSync(ExactBackgroundOneShotRequest("osso", "acct-b", minDelayMs = 0L))
        }
        osSoRejSched.beforeFailing = {}; osSoRejPrefs.failCommits = false
        val osSoRejRestartPrefs = clonePrefs(osSoRejPrefs)
        val osSoRejRestart = coordFor(osSoRejRestartPrefs, osSoRejSched)
        osSoRejRestart.reconcilePendingSuccessors()
        assertEquals(osSoAWork.id, osSoRejSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("osso")]?.id)
        assertTrue(osSoRejRestartPrefs.getBoolean(osSoRejRestart.retryingOneShotKey("osso"), false))

        // Confirming one kind's same-owner replacement MUST preserve sibling pending repair in BOTH directions.
        val sibRepDecls = mapOf("sr" to ExactBackgroundTaskSpec("sr", ExactBackgroundNetworkMode.CONNECTED, false))
        // Direction 1: pending periodic claim survives confirmation of same-owner one-shot replacement.
        val sr1Prefs = FlakyPreferences()
        val sr1Sched = Scheduler()
        val sr1Coord = coordFor(sr1Prefs, sr1Sched, sibRepDecls)
        sr1Coord.requestSync(ExactBackgroundOneShotRequest("sr", "acct-a", minDelayMs = 60_000L))
        sr1Coord.registerSync(request("sr", "acct-a"))
        sr1Sched.periodic.remove(ExactBackgroundSession.uniquePeriodicWorkName("sr"))
        sr1Prefs.edit().putBoolean(sr1Coord.pendingConfirmKey("sr"), true).putString(sr1Coord.pendingPolicyKey("sr"), "replace").commit()
        coordFor(sr1Prefs, failConfirmOneShot(sr1Prefs, sr1Sched), sibRepDecls)
            .requestSync(ExactBackgroundOneShotRequest("sr", "acct-a", minDelayMs = 1_000L))
        coordFor(clonePrefs(sr1Prefs), sr1Sched, sibRepDecls).reconcilePendingSuccessors()
        assertNotNull(sr1Sched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("sr")])
        // Direction 2: pending one-shot survives confirmation of same-owner periodic interval update.
        val sr2Prefs = FlakyPreferences()
        val sr2Sched = Scheduler()
        val sr2Coord = coordFor(sr2Prefs, sr2Sched, sibRepDecls)
        sr2Coord.registerSync(request("sr", "acct-a"))
        sr2Coord.requestSync(ExactBackgroundOneShotRequest("sr", "acct-a", minDelayMs = 10_000L))
        sr2Sched.oneShot.remove(ExactBackgroundSession.uniqueOneShotWorkName("sr"))
        sr2Prefs.edit().putBoolean(sr2Coord.pendingOneShotKey("sr"), true).commit()
        coordFor(sr2Prefs, failConfirmPeriodic(sr2Prefs, sr2Sched), sibRepDecls)
            .registerSync(ExactBackgroundSyncRequest("sr", "acct-a", minIntervalMs = 1_800_000L))
        coordFor(clonePrefs(sr2Prefs), sr2Sched, sibRepDecls).reconcilePendingSuccessors()
        assertNotNull(sr2Sched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("sr")])

        // Losing retryingOneShotKey on restart still holds 1h successor across BOTH unchanged AND
        // upgraded (charging=true) constraint rebind until the predecessor drains, then promotes 1h follow-up.
        val predPrefs = FlakyPreferences()
        val predSched = Scheduler()
        val predCoord = ExactBackgroundCoordinator(ctxFor(predPrefs), predSched, clockMs = { takeClock.get() })
        predCoord.requestSync(ExactBackgroundOneShotRequest("pred", "acct-a", minDelayMs = 0L))
        val predWork = predSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]!!
        val predTok = predWork.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        val predAd = predCoord.beginAttempt("pred", "acct-a", 0L, predTok, isOneShot = true, workId = predWork.id.toString())
            as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        predCoord.requestSync(ExactBackgroundOneShotRequest("pred", "acct-a", minDelayMs = 3_600_000L))
        predPrefs.failNext = 1 // fail saving retryingOneShotKey on RETRY
        predCoord.finishAttempt("pred", predAd.attempt, ExactBackgroundCoordinator.AttemptCompletion.RETRY)
        // Strict upgrade to charging=true transfers successorPredWorkId to rebound W2 and keeps 1h successor.
        val predUpDecls = mapOf("pred" to ExactBackgroundTaskSpec("pred", ExactBackgroundNetworkMode.CONNECTED, true))
        val predUpPrefs = clonePrefs(predPrefs)
        val predUpSched = cloneSched(predSched)
        val predUpCoord = ExactBackgroundCoordinator(ctxFor(predUpPrefs), predUpSched, predUpDecls, true, { takeClock.get() })
        predUpCoord.reconcilePendingSuccessors()
        val reboundPred = predUpSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]!!
        assertTrue(reboundPred.id != predWork.id && reboundPred.workSpec.constraints.requiresCharging())
        assertTrue(predUpPrefs.getBoolean(predUpCoord.successorFlagKey("pred"), false))
        assertEquals(takeClock.get() + 3_600_000L, predUpPrefs.getLong(predUpCoord.successorDueKey("pred"), -1L))
        val reboundAd = predUpCoord.beginAttempt(
            "pred", "acct-a", 0L, predTok, isOneShot = true,
            expectedNetwork = ExactBackgroundNetworkMode.CONNECTED, expectedCharging = true,
            workId = reboundPred.id.toString(),
        ) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        predUpCoord.finishAttempt("pred", reboundAd.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertFalse(predUpPrefs.getBoolean(predUpCoord.successorFlagKey("pred"), false))
        assertEquals(3_600_000L, predUpSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]?.workSpec?.initialDelay)
        // Unchanged constraints keep original W1 until drain (uses cloned scheduler so predSched keeps W1).
        val predRestartPrefs = clonePrefs(predPrefs)
        val predUnchangedSched = cloneSched(predSched)
        val predRestartCoord = ExactBackgroundCoordinator(ctxFor(predRestartPrefs), predUnchangedSched, clockMs = { takeClock.get() })
        predRestartCoord.reconcilePendingSuccessors()
        assertEquals(predWork.id, predUnchangedSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]?.id)
        assertTrue(predRestartPrefs.getBoolean(predRestartCoord.successorFlagKey("pred"), false))
        val predAd2 = predRestartCoord.beginAttempt("pred", "acct-a", 0L, predTok, isOneShot = true, workId = predWork.id.toString())
            as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        predRestartCoord.finishAttempt("pred", predAd2.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertFalse(predRestartPrefs.getBoolean(predRestartCoord.successorFlagKey("pred"), false))
        assertEquals(3_600_000L, predUnchangedSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]?.workSpec?.initialDelay)
        // Periodic wake with lost retryingOneShotKey MUST preserve live W1 predecessor & 1h successor (even under lookupUnavailable).
        val perPredPrefs = clonePrefs(predPrefs)
        val perPredSched = cloneSched(predSched)
        val perPredCoord = ExactBackgroundCoordinator(ctxFor(perPredPrefs), perPredSched, clockMs = { takeClock.get() })
        perPredCoord.registerSync(request("pred", "acct-a"))
        val ppPer = perPredSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("pred")]!!
        val ppTok = ppPer.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        val ppAd = perPredCoord.beginAttempt("pred", "acct-a", 0L, ppTok, isOneShot = false, workId = ppPer.id.toString())
            as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        perPredSched.lookupUnavailable = true
        perPredCoord.requestSync(ExactBackgroundOneShotRequest("pred", "acct-a", minDelayMs = 7_200_000L))
        perPredCoord.finishAttempt("pred", ppAd.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertEquals(predWork.id, perPredSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]?.id)
        assertEquals(takeClock.get() + 3_600_000L, perPredPrefs.getLong(perPredCoord.successorDueKey("pred"), -1L))

        // Periodic drain requesting a follow-up must NOT record a one-shot predecessor dependency:
        // promotes immediately at unwind even with lookupUnavailable=true OR while a 1h one-shot is enqueued.
        val perSuccPrefs = FlakyPreferences()
        val perSuccSched = Scheduler()
        val perSuccCoord = ExactBackgroundCoordinator(ctxFor(perSuccPrefs), perSuccSched, clockMs = { takeClock.get() })
        perSuccCoord.registerSync(request("psuc", "acct-a"))
        val psPerWork = perSuccSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("psuc")]!!
        val psTok = psPerWork.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        val psAd = perSuccCoord.beginAttempt("psuc", "acct-a", 0L, psTok, isOneShot = false, workId = psPerWork.id.toString())
            as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        perSuccCoord.requestSync(ExactBackgroundOneShotRequest("psuc", "acct-a", minDelayMs = 5_000L))
        assertNull(perSuccPrefs.getString(perSuccCoord.successorPredWorkIdKey("psuc"), null))
        perSuccSched.lookupUnavailable = true
        perSuccCoord.finishAttempt("psuc", psAd.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertEquals(5_000L, perSuccSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("psuc")]?.workSpec?.initialDelay)
        perSuccSched.lookupUnavailable = false
        // Periodic worker with empty workId while a 1h one-shot is already enqueued still promotes 5s follow-up.
        perSuccCoord.registerSync(request("psuc2", "acct-a"))
        perSuccCoord.requestSync(ExactBackgroundOneShotRequest("psuc2", "acct-a", minDelayMs = 3_600_000L))
        val ps2Tok = perSuccPrefs.getLong(perSuccCoord.tokenKey("psuc2"), -1L)
        val ps2Ad = perSuccCoord.beginAttempt("psuc2", "acct-a", 0L, ps2Tok, isOneShot = false)
            as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        perSuccCoord.requestSync(ExactBackgroundOneShotRequest("psuc2", "acct-a", minDelayMs = 5_000L))
        perSuccCoord.finishAttempt("psuc2", ps2Ad.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertEquals(5_000L, perSuccSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("psuc2")]?.workSpec?.initialDelay)
        // Interrupted promotion with existing 1m W1 + 1h periodic follow-up preserves 1m deadline on BOTH
        // reconcile-first and W1-admission-first, and keeps W1 without duplicate when W1 already satisfies constraints.
        val keepW1Prefs = FlakyPreferences()
        val keepW1Sched = Scheduler()
        val keepW1Coord = ExactBackgroundCoordinator(ctxFor(keepW1Prefs), keepW1Sched, clockMs = { takeClock.get() })
        keepW1Coord.registerSync(request("kw1", "acct-a"))
        keepW1Coord.requestSync(ExactBackgroundOneShotRequest("kw1", "acct-a", minDelayMs = 60_000L))
        val kw1Orig = keepW1Sched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("kw1")]!!
        val kw1Tok = keepW1Prefs.getLong(keepW1Coord.tokenKey("kw1"), -1L)
        val kw1PerAd = keepW1Coord.beginAttempt("kw1", "acct-a", 0L, kw1Tok, isOneShot = false)
            as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        keepW1Coord.requestSync(ExactBackgroundOneShotRequest("kw1", "acct-a", minDelayMs = 3_600_000L))
        keepW1Coord.finishAttempt("kw1", kw1PerAd.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertEquals(kw1Orig.id, keepW1Sched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("kw1")]?.id)
        assertFalse(keepW1Prefs.getBoolean(keepW1Coord.successorFlagKey("kw1"), false))
        // If clearing that covered 1h successor failed at periodic unwind, cold W1 admission BEFORE reconcile
        // consumes the covered successor (no duplicate on drain, and a 2h request inside W1 keeps full 2h delay)!
        val covPrefs = FlakyPreferences()
        val covSched = Scheduler()
        val covCoord = coordFor(covPrefs, covSched)
        covCoord.registerSync(request("cov", "acct-a"))
        covCoord.requestSync(ExactBackgroundOneShotRequest("cov", "acct-a", minDelayMs = 60_000L))
        val covW1 = covSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("cov")]!!
        val covTok = covPrefs.getLong(covCoord.tokenKey("cov"), -1L)
        val covPerAd = covCoord.beginAttempt("cov", "acct-a", 0L, covTok, isOneShot = false) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        covCoord.requestSync(ExactBackgroundOneShotRequest("cov", "acct-a", minDelayMs = 3_600_000L))
        covPrefs.failNext = 1 // fail consumeCoveredSuccessor commit at periodic unwind
        covCoord.finishAttempt("cov", covPerAd.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertTrue(covPrefs.durable[covCoord.successorFlagKey("cov")] == true)
        takeClock.addAndGet(60_000L)
        val covCold1Sched = cloneSched(covSched)
        val covCold1 = coordFor(clonePrefs(covPrefs), covCold1Sched)
        val covCold1Ad = covCold1.beginAttempt("cov", "acct-a", 0L, covTok, isOneShot = true, workId = covW1.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        covCold1Sched.oneShot.remove(ExactBackgroundSession.uniqueOneShotWorkName("cov"))
        covCold1.finishAttempt("cov", covCold1Ad.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertNull(covCold1Sched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("cov")])
        val covCold2Sched = cloneSched(covSched)
        val covCold2 = coordFor(clonePrefs(covPrefs), covCold2Sched)
        val covCold2Ad = covCold2.beginAttempt("cov", "acct-a", 0L, covTok, isOneShot = true, workId = covW1.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        covCold2.requestSync(ExactBackgroundOneShotRequest("cov", "acct-a", minDelayMs = 7_200_000L))
        covCold2.finishAttempt("cov", covCold2Ad.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertEquals(7_200_000L, covCold2Sched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("cov")]?.workSpec?.initialDelay)
        // Failed successor clear during cold W1 admission stays Busy on repeated same-coordinator retries until writes recover!
        val covFailPrefs = clonePrefs(covPrefs).apply { failCommits = true }
        val covFailCoord = coordFor(covFailPrefs, cloneSched(covSched))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, covFailCoord.beginAttempt("cov", "acct-a", 0L, covTok, isOneShot = true, workId = covW1.id.toString()))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, covFailCoord.beginAttempt("cov", "acct-a", 0L, covTok, isOneShot = true, workId = covW1.id.toString()))
        covFailPrefs.failCommits = false
        assertTrue(covFailCoord.beginAttempt("cov", "acct-a", 0L, covTok, isOneShot = true, workId = covW1.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        assertNull(covFailPrefs.durable[covFailCoord.successorFlagKey("cov")])
        takeClock.addAndGet(-60_000L)
        // Also when W1 was due in 1h and an independent periodic 5s follow-up was saved before crash,
        // cold W1 admission at +1h consumes the already-due 5s successor (no duplicate, 2h in-drain keeps 2h)!
        val duePrefs = FlakyPreferences()
        val dueSched = Scheduler()
        val dueCoord = coordFor(duePrefs, dueSched)
        dueCoord.registerSync(request("covd", "acct-a"))
        dueCoord.requestSync(ExactBackgroundOneShotRequest("covd", "acct-a", minDelayMs = 3_600_000L))
        val dueW1 = dueSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("covd")]!!
        val dueTok = duePrefs.getLong(dueCoord.tokenKey("covd"), -1L)
        assertTrue(dueCoord.beginAttempt("covd", "acct-a", 0L, dueTok, isOneShot = false) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        dueCoord.requestSync(ExactBackgroundOneShotRequest("covd", "acct-a", minDelayMs = 5_000L))
        takeClock.addAndGet(3_600_000L)
        val dueCold1Sched = cloneSched(dueSched)
        val dueCold1 = coordFor(clonePrefs(duePrefs), dueCold1Sched)
        val dueCold1Ad = dueCold1.beginAttempt("covd", "acct-a", 0L, dueTok, isOneShot = true, workId = dueW1.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        dueCold1Sched.oneShot.remove(ExactBackgroundSession.uniqueOneShotWorkName("covd"))
        dueCold1.finishAttempt("covd", dueCold1Ad.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertNull(dueCold1Sched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("covd")])
        val dueCold2Sched = cloneSched(dueSched)
        val dueCold2 = coordFor(clonePrefs(duePrefs), dueCold2Sched)
        val dueCold2Ad = dueCold2.beginAttempt("covd", "acct-a", 0L, dueTok, isOneShot = true, workId = dueW1.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        dueCold2.requestSync(ExactBackgroundOneShotRequest("covd", "acct-a", minDelayMs = 7_200_000L))
        dueCold2.finishAttempt("covd", dueCold2Ad.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertEquals(7_200_000L, dueCold2Sched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("covd")]?.workSpec?.initialDelay)
        takeClock.addAndGet(-3_600_000L)
        // When constraint differs (forcing promotion enqueue), snapshot before enqueue & restart with W1 still installed:
        var kwSnap: FlakyPreferences? = null
        val kwUpDecls = mapOf("kw2" to ExactBackgroundTaskSpec("kw2", ExactBackgroundNetworkMode.CONNECTED, true))
        val kw2Prefs = FlakyPreferences()
        val kw2Sched = Scheduler()
        val kw2Base = coordFor(kw2Prefs, kw2Sched)
        kw2Base.registerSync(request("kw2", "acct-a"))
        kw2Base.requestSync(ExactBackgroundOneShotRequest("kw2", "acct-a", minDelayMs = 60_000L))
        val kw2W1 = kw2Sched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("kw2")]!!
        val kw2Tok = kw2Prefs.getLong(kw2Base.tokenKey("kw2"), -1L)
        val kw2PerAd = kw2Base.beginAttempt("kw2", "acct-a", 0L, kw2Tok, isOneShot = false) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        kw2Base.requestSync(ExactBackgroundOneShotRequest("kw2", "acct-a", minDelayMs = 3_600_000L, charging = true))
        val kw2SnapCoord = coordFor(
            kw2Prefs,
            object : ExactWorkScheduler by kw2Sched {
                override fun enqueueUniqueOneTimeWork(name: String, policy: ExistingWorkPolicy, work: OneTimeWorkRequest) {
                    kwSnap = clonePrefs(kw2Prefs)
                    throw IllegalStateException("stop before enqueue")
                }
            },
            kwUpDecls,
        )
        assertThrows(IllegalStateException::class.java) { kw2SnapCoord.finishAttempt("kw2", kw2PerAd.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED) }
        val kwRecSched = cloneSched(kw2Sched)
        coordFor(clonePrefs(kwSnap!!), kwRecSched, kwUpDecls).reconcilePendingSuccessors()
        assertEquals(60_000L, kwRecSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("kw2")]?.workSpec?.initialDelay)
        val kwAdmCoord = coordFor(clonePrefs(kwSnap!!), cloneSched(kw2Sched))
        assertTrue(kwAdmCoord.beginAttempt("kw2", "acct-a", 0L, kw2Tok, isOneShot = true, workId = kw2W1.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)

        // Terminal FAILED (first attempt AND after prior RETRY) with failed cleanup commit MUST retire dead W1:
        // promotes 1h successor (even across charging=true upgrade without rebinding dead W1), works in live
        // process without restart, and lets a fresh post-restart 1h request keep its full 1h delay.
        fun seedFailedOneShot(
            taskId: String,
            priorRetry: Boolean,
            succDelayMs: Long?,
            withPeriodic: Boolean = false,
        ): Triple<FlakyPreferences, Scheduler, ExactBackgroundCoordinator> {
            val p = FlakyPreferences()
            val s = Scheduler()
            val c = coordFor(p, s)
            if (withPeriodic) c.registerSync(request(taskId, "acct-a"))
            c.requestSync(ExactBackgroundOneShotRequest(taskId, "acct-a", minDelayMs = 0L))
            val w = s.oneShot[ExactBackgroundSession.uniqueOneShotWorkName(taskId)]!!
            val tok = w.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
            val ad1 = c.beginAttempt(taskId, "acct-a", 0L, tok, isOneShot = true, workId = w.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
            if (succDelayMs != null) c.requestSync(ExactBackgroundOneShotRequest(taskId, "acct-a", minDelayMs = succDelayMs))
            val termAd = if (priorRetry) {
                c.finishAttempt(taskId, ad1.attempt, ExactBackgroundCoordinator.AttemptCompletion.RETRY)
                c.beginAttempt(taskId, "acct-a", 0L, tok, isOneShot = true, workId = w.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
            } else ad1
            p.failCommits = true
            assertFalse(c.finishAttempt(taskId, termAd.attempt, ExactBackgroundCoordinator.AttemptCompletion.FAILED))
            p.failCommits = false
            s.oneShot.remove(ExactBackgroundSession.uniqueOneShotWorkName(taskId)) // terminal FAILED in WM
            return Triple(p, s, c)
        }
        val (failRetPrefs, failRetSched, _) = seedFailedOneShot("fr", priorRetry = true, succDelayMs = 3_600_000L)
        coordFor(clonePrefs(failRetPrefs), failRetSched).reconcilePendingSuccessors()
        assertEquals(3_600_000L, failRetSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("fr")]?.workSpec?.initialDelay)
        val (_, frLiveSched, frLiveCoord) = seedFailedOneShot("frl", priorRetry = true, succDelayMs = 3_600_000L)
        frLiveCoord.reconcilePendingSuccessors()
        assertEquals(3_600_000L, frLiveSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("frl")]?.workSpec?.initialDelay)
        // First-attempt FAILED with 1h successor: unchanged restart AND strict charging=true upgrade both promote 1h follow-up!
        val (frFirstPrefs, frFirstSched, _) = seedFailedOneShot("frf", priorRetry = false, succDelayMs = 3_600_000L)
        val frfUpSched = cloneSched(frFirstSched)
        val frfUpDecls = mapOf("frf" to ExactBackgroundTaskSpec("frf", ExactBackgroundNetworkMode.CONNECTED, true))
        coordFor(clonePrefs(frFirstPrefs), frfUpSched, frfUpDecls).reconcilePendingSuccessors()
        val frfUpWork = frfUpSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("frf")]!!
        assertTrue(frfUpWork.workSpec.constraints.requiresCharging())
        assertEquals(3_600_000L, frfUpWork.workSpec.initialDelay)
        coordFor(clonePrefs(frFirstPrefs), frFirstSched).reconcilePendingSuccessors()
        assertEquals(3_600_000L, frFirstSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("frf")]?.workSpec?.initialDelay)
        // First-attempt FAILED with NO successor + restart: lookupUnavailable defers without immediate replace,
        // restoring lookup gives full 1h delay for dead W1 (and keeps 1m for live W1); periodic completion also prunes dead W1!
        val (frNoSuccFirstPrefs, frNoSuccFirstSched, _) = seedFailedOneShot("frf0", priorRetry = false, succDelayMs = null)
        frNoSuccFirstSched.lookupUnavailable = true
        assertThrows(IllegalStateException::class.java) {
            coordFor(clonePrefs(frNoSuccFirstPrefs), frNoSuccFirstSched).requestSync(ExactBackgroundOneShotRequest("frf0", "acct-a", minDelayMs = 3_600_000L))
        }
        assertNull(frNoSuccFirstSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("frf0")])
        frNoSuccFirstSched.lookupUnavailable = false
        coordFor(clonePrefs(frNoSuccFirstPrefs), frNoSuccFirstSched).requestSync(ExactBackgroundOneShotRequest("frf0", "acct-a", minDelayMs = 3_600_000L))
        assertEquals(3_600_000L, frNoSuccFirstSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("frf0")]?.workSpec?.initialDelay)
        // Periodic completion after terminal first-attempt W1 (no retry, no initial successor) promotes 1h follow-up (NOT 0ms)!
        val (frPerPrefs, frPerSched, _) = seedFailedOneShot("frp", priorRetry = false, succDelayMs = null, withPeriodic = true)
        val frPerRestart = coordFor(clonePrefs(frPerPrefs), frPerSched)
        val frPerWork = frPerSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("frp")]!!
        val frPerTok = frPerWork.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        val frPerAd = frPerRestart.beginAttempt("frp", "acct-a", 0L, frPerTok, isOneShot = false, workId = frPerWork.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        frPerRestart.requestSync(ExactBackgroundOneShotRequest("frp", "acct-a", minDelayMs = 3_600_000L))
        frPerRestart.finishAttempt("frp", frPerAd.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertEquals(3_600_000L, frPerSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("frp")]?.workSpec?.initialDelay)
        // Prior-RETRY FAILED with NO successor + restart -> fresh 0ms request installs real work!
        val (frNoSuccPrefs, frNoSuccSched, _) = seedFailedOneShot("fr2", priorRetry = true, succDelayMs = null)
        coordFor(clonePrefs(frNoSuccPrefs), frNoSuccSched).requestSync(ExactBackgroundOneShotRequest("fr2", "acct-a", minDelayMs = 0L))
        assertNotNull(frNoSuccSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("fr2")])

        // Interrupted constraint rebind (before enqueue with W1 still installed, AND after enqueue with W2 installed)
        // MUST preserve the 1h successor across double reconciliation; failed initial commit on cold W1 stays retryable.
        val intRebindPrefs = clonePrefs(predPrefs)
        val intRebindSched = cloneSched(predSched)
        var capturedAtEnqueue: FlakyPreferences? = null
        val intRebindCoord = ExactBackgroundCoordinator(
            ctxFor(intRebindPrefs),
            object : ExactWorkScheduler by intRebindSched {
                override fun enqueueUniqueOneTimeWork(name: String, policy: ExistingWorkPolicy, work: OneTimeWorkRequest) {
                    capturedAtEnqueue = clonePrefs(intRebindPrefs)
                    intRebindSched.enqueueUniqueOneTimeWork(name, policy, work)
                }
            },
            predUpDecls, true, { takeClock.get() },
        )
        intRebindCoord.reconcilePendingSuccessors()
        // Case A: crashed before enqueue (W1 still installed) -> reconcile twice installs charging W3 & keeps 1h successor!
        val beforeEnqSched = cloneSched(predSched)
        assertEquals(predWork.id, beforeEnqSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]?.id)
        val beforeEnqPrefs = clonePrefs(capturedAtEnqueue!!)
        val beforeEnqCoord = ExactBackgroundCoordinator(ctxFor(beforeEnqPrefs), beforeEnqSched, predUpDecls, true, { takeClock.get() })
        beforeEnqCoord.reconcilePendingSuccessors()
        beforeEnqCoord.reconcilePendingSuccessors()
        val repairedPred = beforeEnqSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]!!
        assertTrue(repairedPred.workSpec.constraints.requiresCharging())
        assertTrue(beforeEnqPrefs.getBoolean(beforeEnqCoord.successorFlagKey("pred"), false))
        // Interrupted B takeover over interrupted charging rebind (neither W2 nor B installed, W1 still in WM):
        // restoring A keeps pending W2 + predecessor tie -> reconcile installs W3 with pred link -> drain promotes 1h follow-up!
        val dblIntPrefs = clonePrefs(capturedAtEnqueue!!)
        val dblIntSched = cloneSched(predSched)
        dblIntSched.failNextEnqueue = true
        dblIntSched.beforeFailing = { dblIntPrefs.failCommits = true }
        assertThrows(IllegalStateException::class.java) {
            coordFor(dblIntPrefs, dblIntSched).requestSync(ExactBackgroundOneShotRequest("pred", "acct-b", minDelayMs = 0L))
        }
        dblIntSched.beforeFailing = {}
        dblIntPrefs.failCommits = false
        val dblIntRecPrefs = clonePrefs(dblIntPrefs)
        val dblIntRecCoord = coordFor(dblIntRecPrefs, dblIntSched, predUpDecls)
        dblIntRecCoord.reconcilePendingSuccessors()
        dblIntRecCoord.reconcilePendingSuccessors()
        val w3Pred = dblIntSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]!!
        assertTrue(w3Pred.workSpec.constraints.requiresCharging())
        assertEquals(w3Pred.id.toString(), dblIntRecPrefs.getString(dblIntRecCoord.successorPredWorkIdKey("pred"), null))
        val w3Ad = dblIntRecCoord.beginAttempt("pred", "acct-a", 0L, predTok, isOneShot = true, expectedNetwork = ExactBackgroundNetworkMode.CONNECTED, expectedCharging = true, workId = w3Pred.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        dblIntRecCoord.finishAttempt("pred", w3Ad.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertEquals(3_600_000L, dblIntSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]?.workSpec?.initialDelay)
        // Case B: crashed after enqueue (W2 already installed) -> reconcile confirms W2 & keeps 1h successor!
        val afterEnqPrefs = clonePrefs(capturedAtEnqueue!!)
        val afterEnqSched = cloneSched(intRebindSched)
        val w2IdBeforeRestart = afterEnqSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]!!.id
        val afterEnqCoord = ExactBackgroundCoordinator(ctxFor(afterEnqPrefs), afterEnqSched, predUpDecls, true, { takeClock.get() })
        afterEnqCoord.reconcilePendingSuccessors()
        assertEquals(w2IdBeforeRestart, afterEnqSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]?.id)
        assertTrue(afterEnqPrefs.getBoolean(afterEnqCoord.successorFlagKey("pred"), false))
        // Failed initial commit + failed rollback during cold W1 strict rebind records pendingRestores so
        // W1 stays Busy while storage is unavailable and rebounds cleanly once storage recovers (never dropped)!
        val failEditPrefs = clonePrefs(predPrefs)
        val failEditSched = cloneSched(predSched)
        assertEquals(predWork.id, failEditSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]?.id)
        val failEditCoord = coordFor(failEditPrefs, failEditSched, predUpDecls)
        fun tryColdPred() = failEditCoord.beginAttempt(
            "pred", "acct-a", 0L, predTok, isOneShot = true,
            expectedNetwork = ExactBackgroundNetworkMode.CONNECTED, expectedCharging = false,
            workId = predWork.id.toString(),
        )
        failEditPrefs.failCommits = true
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, tryColdPred())
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, tryColdPred())
        failEditPrefs.failCommits = false
        // Same-process retry of W1 once storage recovers MUST rebind (NOT falsely drop without rebinding)!
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Rejected, tryColdPred())
        assertTrue(failEditSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pred")]!!.workSpec.constraints.requiresCharging())

        // Promoted W2 whose confirm commit failed MUST consume its own successor on cold admission,
        // skip strict constraint rebind during lookup outage, and match direct requestSync(hasLeftoverSuccessor).
        val promPrefs = FlakyPreferences()
        val promSched = Scheduler()
        val promCoord = ExactBackgroundCoordinator(
            ctxFor(promPrefs),
            object : ExactWorkScheduler by promSched {
                override fun enqueueUniqueOneTimeWork(name: String, policy: ExistingWorkPolicy, work: OneTimeWorkRequest) {
                    promSched.enqueueUniqueOneTimeWork(name, policy, work)
                    if (promPrefs.getBoolean(ExactBackgroundPrefs.pendingTakeoverKey("pm"), false)) {
                        promPrefs.failNext = 1 // fail confirm commit right after W2 enqueue
                    }
                }
            },
            clockMs = { takeClock.get() },
        )
        promCoord.requestSync(ExactBackgroundOneShotRequest("pm", "acct-a", minDelayMs = 0L))
        val pmW1 = promSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pm")]!!
        val pmTok = pmW1.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        val pmAd1 = promCoord.beginAttempt("pm", "acct-a", 0L, pmTok, isOneShot = true, workId = pmW1.id.toString())
            as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        promCoord.requestSync(ExactBackgroundOneShotRequest("pm", "acct-a", minDelayMs = 0L))
        promCoord.finishAttempt("pm", pmAd1.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        val pmW2 = promSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pm")]!!
        assertTrue(promPrefs.durable[promCoord.successorFlagKey("pm")] == true)
        // Lookup outage during strict charging=true upgrade MUST skip rebind until promotion resolves -> 1 drain, no dup!
        val pmOutageDecls = mapOf("pm" to ExactBackgroundTaskSpec("pm", ExactBackgroundNetworkMode.CONNECTED, true))
        val pmOutSched = cloneSched(promSched)
        val pmOutCoord = ExactBackgroundCoordinator(ctxFor(clonePrefs(promPrefs)), pmOutSched, pmOutageDecls, true, { takeClock.get() })
        pmOutSched.lookupUnavailable = true
        pmOutCoord.reconcilePendingSuccessors()
        assertEquals(pmW2.id, pmOutSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pm")]?.id)
        pmOutSched.lookupUnavailable = false
        pmOutCoord.reconcilePendingSuccessors()
        val pmW3 = pmOutSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pm")]!!
        assertTrue(pmW3.workSpec.constraints.requiresCharging())
        val pmW3Ad = pmOutCoord.beginAttempt("pm", "acct-a", 0L, pmTok, isOneShot = true, expectedNetwork = ExactBackgroundNetworkMode.CONNECTED, expectedCharging = true, workId = pmW3.id.toString())
            as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        pmOutSched.oneShot.remove(ExactBackgroundSession.uniqueOneShotWorkName("pm"))
        pmOutCoord.finishAttempt("pm", pmW3Ad.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertNull(pmOutSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pm")])
        // Direct same-account requestSync absorbing a leftover successor with failed confirm also consumes successor on cold W2!
        val dirSuccPrefs = FlakyPreferences()
        val dirSuccSched = Scheduler()
        val dirBase = coordFor(dirSuccPrefs, dirSuccSched)
        dirBase.markInFlight("ds", "acct-a", 0L)
        dirBase.requestSync(ExactBackgroundOneShotRequest("ds", "acct-a", minDelayMs = 0L))
        dirSuccSched.failNextEnqueue = true
        assertThrows(IllegalStateException::class.java) { dirBase.clearInFlightAndPromoteSuccessor("ds", "acct-a", 0L, succeeded = true) }
        coordFor(dirSuccPrefs, failConfirmOneShot(dirSuccPrefs, dirSuccSched))
            .requestSync(ExactBackgroundOneShotRequest("ds", "acct-a", minDelayMs = 60_000L))
        val dsW2 = dirSuccSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("ds")]!!
        val dsTok = dsW2.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        val dsColdSched = cloneSched(dirSuccSched)
        val dsColdCoord = coordFor(clonePrefs(dirSuccPrefs), dsColdSched)
        val dsAd = dsColdCoord.beginAttempt("ds", "acct-a", 0L, dsTok, isOneShot = true, workId = dsW2.id.toString())
            as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        dsColdCoord.requestSync(ExactBackgroundOneShotRequest("ds", "acct-a", minDelayMs = 3_600_000L))
        dsColdCoord.finishAttempt("ds", dsAd.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertEquals(3_600_000L, dsColdSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("ds")]?.workSpec?.initialDelay)
        // Pending periodic rollback during strict reconcile MUST stop one-shot upgrade until rollback flushes!
        val bothPrefs = FlakyPreferences()
        val bothSched = Scheduler()
        val bothBase = coordFor(bothPrefs, bothSched)
        bothBase.registerSync(request("both", "acct-a"))
        bothBase.requestSync(ExactBackgroundOneShotRequest("both", "acct-a", minDelayMs = 60_000L))
        val bothW1 = bothSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("both")]!!
        val bothDecls = mapOf("both" to ExactBackgroundTaskSpec("both", ExactBackgroundNetworkMode.CONNECTED, true))
        val bothStrict = coordFor(bothPrefs, bothSched, bothDecls)
        bothPrefs.failNext = 2 // fail periodic rebind edit + its rollback -> records pendingRestores["both"]
        bothStrict.reconcilePendingSuccessors()
        assertEquals(bothW1.id, bothSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("both")]?.id)
        bothStrict.reconcilePendingSuccessors()
        val bothW2 = bothSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("both")]!!
        assertTrue(bothW2.workSpec.constraints.requiresCharging())
        val bothTok = bothW2.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        assertTrue(bothStrict.beginAttempt("both", "acct-a", 0L, bothTok, isOneShot = true, expectedNetwork = ExactBackgroundNetworkMode.CONNECTED, expectedCharging = true, workId = bothW2.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        // Cold-admit W2 on fresh coordinator BEFORE reconciliation -> drains with NO duplicate re-enqueue;
        // repeated admission while commits fail MUST stay Busy on BOTH cold and original coordinators until recovery!
        val pmCold1Sched = cloneSched(promSched)
        val pmCold1Coord = coordFor(clonePrefs(promPrefs), pmCold1Sched)
        val pmCold1Ad = pmCold1Coord.beginAttempt("pm", "acct-a", 0L, pmTok, isOneShot = true, workId = pmW2.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        pmCold1Sched.oneShot.remove(ExactBackgroundSession.uniqueOneShotWorkName("pm"))
        pmCold1Coord.finishAttempt("pm", pmCold1Ad.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertNull(pmCold1Sched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pm")])
        val pmCold2Sched = cloneSched(promSched)
        val pmCold2Coord = coordFor(clonePrefs(promPrefs), pmCold2Sched)
        val pmCold2Ad = pmCold2Coord.beginAttempt("pm", "acct-a", 0L, pmTok, isOneShot = true, workId = pmW2.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        pmCold2Coord.requestSync(ExactBackgroundOneShotRequest("pm", "acct-a", minDelayMs = 3_600_000L))
        pmCold2Coord.finishAttempt("pm", pmCold2Ad.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertEquals(3_600_000L, pmCold2Sched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pm")]?.workSpec?.initialDelay)
        val pmFailPrefs = clonePrefs(promPrefs).apply { failCommits = true }
        val pmFailCoord = coordFor(pmFailPrefs, cloneSched(promSched))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, pmFailCoord.beginAttempt("pm", "acct-a", 0L, pmTok, isOneShot = true, workId = pmW2.id.toString()))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, pmFailCoord.beginAttempt("pm", "acct-a", 0L, pmTok, isOneShot = true, workId = pmW2.id.toString()))
        pmFailPrefs.failCommits = false
        assertTrue(pmFailCoord.beginAttempt("pm", "acct-a", 0L, pmTok, isOneShot = true, workId = pmW2.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        assertNull(pmFailPrefs.durable[pmFailCoord.pendingTakeoverKey("pm")])
        assertNull(pmFailPrefs.durable[pmFailCoord.successorFlagKey("pm")])
        // Unregistering an unconfirmed promoted W2 supersedes any queued restore and NEVER resurrects canceled work!
        val unregPmPrefs = clonePrefs(promPrefs)
        val unregPmSched = cloneSched(promSched)
        val unregPmCoord = coordFor(unregPmPrefs, unregPmSched)
        unregPmPrefs.failNext = 2
        unregPmCoord.reconcilePendingSuccessors()
        assertTrue(unregPmCoord.unregisterSync("pm"))
        val unregPmTok = unregPmPrefs.getLong(unregPmCoord.tokenKey("pm"), -1L)
        unregPmCoord.reconcilePendingSuccessors()
        unregPmCoord.reconcilePendingSuccessors()
        assertNull(unregPmSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pm")])
        assertEquals(unregPmTok, unregPmPrefs.getLong(unregPmCoord.tokenKey("pm"), -1L))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Rejected, unregPmCoord.beginAttempt("pm", "acct-a", 0L, pmTok, isOneShot = true, workId = pmW2.id.toString()))
        coordFor(clonePrefs(unregPmPrefs), unregPmSched).reconcilePendingSuccessors()
        assertNull(unregPmSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("pm")])
        // Same-process admission on original promCoord right after failed confirm also stays Busy until writes recover!
        promPrefs.failCommits = true
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, promCoord.beginAttempt("pm", "acct-a", 0L, pmTok, isOneShot = true, workId = pmW2.id.toString()))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, promCoord.beginAttempt("pm", "acct-a", 0L, pmTok, isOneShot = true, workId = pmW2.id.toString()))
        promPrefs.failCommits = false
        assertTrue(promCoord.beginAttempt("pm", "acct-a", 0L, pmTok, isOneShot = true, workId = pmW2.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        assertNull(promPrefs.durable[promCoord.pendingTakeoverKey("pm")])
        assertNull(promPrefs.durable[promCoord.successorFlagKey("pm")])

        // Interrupted unregisterSync (first periodic cancel fails) AND interrupted periodic constraint upgrade
        // followed by cross-account one-shot takeover with failed cancel BOTH remove old periodic job on reconcile.
        val unregPrefs = FlakyPreferences()
        val unregSched = Scheduler()
        val unregCoord = coordFor(unregPrefs, unregSched)
        unregCoord.registerSync(request("ur", "acct-a"))
        unregSched.failCancelName = ExactBackgroundSession.uniquePeriodicWorkName("ur")
        assertThrows(IllegalStateException::class.java) { unregCoord.unregisterSync("ur") }
        assertNotNull(unregSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("ur")])
        coordFor(clonePrefs(unregPrefs), unregSched).reconcilePendingSuccessors()
        assertNull(unregSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("ur")])
        val candPrefs = FlakyPreferences()
        val candSched = Scheduler()
        val candCoord = coordFor(candPrefs, candSched)
        candCoord.registerSync(request("cand", "acct-a"))
        candPrefs.edit().putString(candCoord.periodicWorkIdKey("cand"), "exact.bg.install.uninstalled-candidate").putBoolean(candCoord.pendingConfirmKey("cand"), true).commit()
        candSched.failCancelName = ExactBackgroundSession.uniquePeriodicWorkName("cand")
        assertThrows(IllegalStateException::class.java) { candCoord.requestSync(ExactBackgroundOneShotRequest("cand", "acct-b", minDelayMs = 0L)) }
        assertNotNull(candSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("cand")])
        coordFor(clonePrefs(candPrefs), candSched).reconcilePendingSuccessors()
        assertNull(candSched.periodic[ExactBackgroundSession.uniquePeriodicWorkName("cand")])

        // Rejected transfer with finished one-shot W1, durable 1h successor for A, and NO periodic owner:
        // preserves A's 1h successor when A stays signed in, and drops it if A signs out.
        val rejSuccPrefs = FlakyPreferences()
        val rejSuccSched = Scheduler()
        val rejSuccCoord = coordFor(rejSuccPrefs, rejSuccSched)
        rejSuccCoord.requestSync(ExactBackgroundOneShotRequest("rs", "acct-a", minDelayMs = 0L))
        val rsW1 = rejSuccSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("rs")]!!
        val rsTok = rsW1.workSpec.input.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        assertTrue(rejSuccCoord.beginAttempt("rs", "acct-a", 0L, rsTok, isOneShot = true, workId = rsW1.id.toString()) is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        rejSuccCoord.requestSync(ExactBackgroundOneShotRequest("rs", "acct-a", minDelayMs = 3_600_000L))
        rejSuccSched.failNextEnqueue = true
        rejSuccSched.beforeFailing = { rejSuccPrefs.failCommits = true }
        assertThrows(IllegalStateException::class.java) {
            rejSuccCoord.requestSync(ExactBackgroundOneShotRequest("rs", "acct-b", minDelayMs = 0L))
        }
        rejSuccSched.beforeFailing = {}
        rejSuccPrefs.failCommits = false
        rejSuccSched.oneShot.remove(ExactBackgroundSession.uniqueOneShotWorkName("rs")) // W1 finished
        val rsAliveSched = cloneSched(rejSuccSched)
        coordFor(clonePrefs(rejSuccPrefs), rsAliveSched).reconcilePendingSuccessors()
        assertEquals(3_600_000L, rsAliveSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("rs")]?.workSpec?.initialDelay)
        val rsSignOutSched = cloneSched(rejSuccSched)
        val rsSignOutCoord = coordFor(clonePrefs(rejSuccPrefs), rsSignOutSched)
        rsSignOutCoord.cancelAccountSchedules("acct-a")
        rsSignOutCoord.reconcilePendingSuccessors()
        assertNull(rsSignOutSched.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("rs")])
    }

    @Test
    fun registrationTokenActiveAttemptFencingRetrySuccessorTakeoverAndPendingConfirmWork() {
        val now = AtomicLong(500_000L)
        val scheduler = Scheduler()
        val coord = ExactBackgroundCoordinator(app, scheduler, clockMs = { now.get() })

        // 1. Cross-account takeover via requestSync cancels prior owner's periodic work and revokes active attempt.
        coord.registerSync(request("shared", "acct-a"))
        val tokenA = owners.getLong(coord.tokenKey("shared"), -1L)
        val admittedA = coord.beginAttempt("shared", "acct-a", 0L, tokenA, isOneShot = false)
        assertTrue(admittedA is ExactBackgroundCoordinator.AttemptAdmission.Admitted)
        val attemptA = (admittedA as ExactBackgroundCoordinator.AttemptAdmission.Admitted).attempt
        // Concurrent second attempt for same taskId returns Busy (no overlapping periodic + one-shot runs).
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, coord.beginAttempt("shared", "acct-a", 0L, tokenA, isOneShot = false))
        coord.requestSync(ExactBackgroundOneShotRequest("shared", "acct-b", minDelayMs = 1_000L))
        assertFalse(coord.isAttemptCurrent("shared", attemptA))
        assertTrue(ExactBackgroundSession.uniquePeriodicWorkName("shared") in scheduler.canceledNames)
        assertNull(owners.getString("account:${ExactBackgroundSession.uniquePeriodicWorkName("shared")}", null))
        coord.finishAttempt("shared", attemptA, ExactBackgroundCoordinator.AttemptCompletion.REVOKED)

        // 2. One-shot RETRY must NOT overwrite WorkManager retry with a delayed successor; DRAINED promotes it.
        val tokenB = owners.getLong(coord.tokenKey("shared"), -1L)
        val admittedB = coord.beginAttempt("shared", "acct-b", 0L, tokenB, isOneShot = true) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        coord.requestSync(ExactBackgroundOneShotRequest("shared", "acct-b", minDelayMs = 3_600_000L))
        val beforeRetryOneShot = scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("shared")]
        coord.finishAttempt("shared", admittedB.attempt, ExactBackgroundCoordinator.AttemptCompletion.RETRY)
        assertEquals(beforeRetryOneShot?.workSpec?.initialDelay, scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("shared")]?.workSpec?.initialDelay)
        assertTrue(owners.getBoolean(coord.successorFlagKey("shared"), false))
        // Reconciling, finishing a periodic attempt, OR issuing a new 2h request during backoff
        // must NOT replace the retry or consume the 1h successor!
        coord.reconcilePendingSuccessors()
        coord.registerSync(request("shared", "acct-b"))
        val perDuringRetry = coord.beginAttempt("shared", "acct-b", 0L, tokenB, isOneShot = false) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        coord.finishAttempt("shared", perDuringRetry.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        coord.requestSync(ExactBackgroundOneShotRequest("shared", "acct-b", minDelayMs = 7_200_000L))
        assertTrue(owners.getBoolean(coord.successorFlagKey("shared"), false))
        assertEquals(beforeRetryOneShot?.id, scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("shared")]?.id)
        ExactBackgroundCoordinator(app, scheduler, clockMs = { now.get() }).reconcilePendingSuccessors()
        assertTrue(owners.getBoolean(coord.successorFlagKey("shared"), false))
        assertEquals(beforeRetryOneShot?.id, scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("shared")]?.id)

        val retryAdmitted = coord.beginAttempt("shared", "acct-b", 0L, tokenB, isOneShot = true) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        coord.finishAttempt("shared", retryAdmitted.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertFalse(owners.getBoolean(coord.successorFlagKey("shared"), false))
        assertEquals(3_600_000L, scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("shared")]?.workSpec?.initialDelay)

        // 3. Failed requestSync enqueue rolls back oneShot prefs cleanly.
        scheduler.failNextEnqueue = true
        assertThrows(IllegalStateException::class.java) { coord.requestSync(ExactBackgroundOneShotRequest("rollback-once", "acct-b", minDelayMs = 5_000L)) }
        assertNull(owners.getString(coord.oneShotAccountKey("rollback-once"), null))
        assertFalse(owners.contains(coord.oneShotDueKey("rollback-once")))

        // 4. Leftover pendingConfirm (process death before enqueue) repairs on identical registerSync;
        //    if the existing periodic worker already ran, admission clears pendingConfirm so repeat registerSync stays idempotent.
        coord.registerSync(request("crash-repair", "acct-c"))
        val periodicName = ExactBackgroundSession.uniquePeriodicWorkName("crash-repair")
        assertEquals(1, scheduler.periodicEnqueueCount[periodicName])
        owners.edit().putBoolean(coord.pendingConfirmKey("crash-repair"), true).commit()
        coord.registerSync(request("crash-repair", "acct-c"))
        assertEquals(2, scheduler.periodicEnqueueCount[periodicName])
        assertFalse(owners.getBoolean(coord.pendingConfirmKey("crash-repair"), false))

        val crToken = owners.getLong(coord.tokenKey("crash-repair"), -1L)
        val crIdBefore = scheduler.periodic[periodicName]?.id
        val crSpec = scheduler.periodic[periodicName]?.workSpec?.input?.getString(ExactOutboxWakeWorker.KEY_PERIODIC_SPEC)
        owners.edit()
            .putBoolean(coord.pendingConfirmKey("crash-repair"), true)
            .putString(coord.pendingPolicyKey("crash-repair"), "replace")
            .putLong(coord.periodicDueKey("crash-repair"), now.get() + 900_000L)
            .commit()
        now.addAndGet(960_000L)
        val crAdmitted = coord.beginAttempt("crash-repair", "acct-c", 0L, crToken, isOneShot = false, expectedSpec = crSpec) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        coord.finishAttempt("crash-repair", crAdmitted.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        coord.registerSync(request("crash-repair", "acct-c"))
        assertEquals(2, scheduler.periodicEnqueueCount[periodicName])
        assertEquals(crIdBefore, scheduler.periodic[periodicName]?.id)
        // Old periodic worker with stale spec must NOT clear pendingConfirm for an un-enqueued 1h interval update.
        owners.edit()
            .putString("spec:$periodicName", "0:3600000:connected:false")
            .putBoolean(coord.pendingConfirmKey("crash-repair"), true)
            .putString(coord.pendingPolicyKey("crash-repair"), "update")
            .commit()
        val staleSpecAdmitted = coord.beginAttempt("crash-repair", "acct-c", 0L, crToken, isOneShot = false, expectedSpec = crSpec) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        coord.finishAttempt("crash-repair", staleSpecAdmitted.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertTrue(owners.getBoolean(coord.pendingConfirmKey("crash-repair"), false))
        coord.registerSync(ExactBackgroundSyncRequest("crash-repair", "acct-c", 3_600_000L))
        assertEquals(3, scheduler.periodicEnqueueCount[periodicName])
        assertFalse(owners.getBoolean(coord.pendingConfirmKey("crash-repair"), false))

        // 5. Sign-out clears successor-only tasks for acct-b without disturbing acct-c;
        //    stale pre-sign-out oneShotDue never advances a fresh post-sign-in 1h request.
        assertTrue(coord.cancelAccountSchedules("acct-b") >= 1)
        assertNotNull(scheduler.periodic[periodicName])
        owners.edit().putString(coord.oneShotAccountKey("stale-due"), "acct-d").putLong(coord.oneShotEpochKey("stale-due"), 0L).putLong(coord.oneShotDueKey("stale-due"), now.get()).putLong(ExactOutboxWakeWorker.epochKey("acct-d"), 1L).commit()
        coord.requestSync(ExactBackgroundOneShotRequest("stale-due", "acct-d", minDelayMs = 3_600_000L))
        assertEquals(3_600_000L, scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("stale-due")]?.workSpec?.initialDelay)

        // 6. Attempt-bound authority refuses claims after revocation, and terminal FAILED clears
        //    oneShotDue while promoting durable successor demand.
        val tokenD = owners.getLong(coord.tokenKey("stale-due"), -1L)
        val admittedD = coord.beginAttempt("stale-due", "acct-d", 1L, tokenD, isOneShot = true) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        val authD = ExactBackgroundWakeAuthority("stale-due", "acct-d", 1L, tokenD, coord, admittedD.attempt)
        assertEquals("ok", authD.claim { "ok" })
        coord.requestSync(ExactBackgroundOneShotRequest("stale-due", "acct-d", minDelayMs = 5_000L))
        coord.finishAttempt("stale-due", admittedD.attempt, ExactBackgroundCoordinator.AttemptCompletion.FAILED)
        assertNull(authD.claim { "late" })
        assertFalse(owners.getBoolean(coord.successorFlagKey("stale-due"), false))
        assertEquals(5_000L, scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("stale-due")]?.workSpec?.initialDelay)

        // 7. Strict manifest coordinator rebinds both periodic + one-shot together without bricking
        //    either sibling, retries failed periodic rebinds on next reconcile, retires removed IDs,
        //    and rejects tokenless legacy work.
        coord.registerSync(ExactBackgroundSyncRequest("strict-upgrade", "acct-s", 900_000L))
        coord.requestSync(ExactBackgroundOneShotRequest("strict-upgrade", "acct-s", minDelayMs = 60_000L))
        val strictCoord = ExactBackgroundCoordinator(
            app, scheduler,
            mapOf(
                "strict-only" to ExactBackgroundTaskSpec("strict-only", ExactBackgroundNetworkMode.UNMETERED, true),
                "strict-upgrade" to ExactBackgroundTaskSpec("strict-upgrade", ExactBackgroundNetworkMode.UNMETERED, true),
            ),
            true, { now.get() },
        )
        // Fail first periodic rebind enqueue, then reconcile again without explicit registration;
        // verify BOTH periodic and one-shot installed constraints & actual inputData pass admission.
        scheduler.failNextEnqueue = true
        strictCoord.reconcilePendingSuccessors()
        strictCoord.reconcilePendingSuccessors()
        val reboundPeriodic = scheduler.periodic[ExactBackgroundSession.uniquePeriodicWorkName("strict-upgrade")]!!
        val reboundOneShot = scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("strict-upgrade")]!!
        assertEquals(NetworkType.UNMETERED, reboundPeriodic.workSpec.constraints.requiredNetworkType)
        assertTrue(reboundPeriodic.workSpec.constraints.requiresCharging())
        assertEquals(NetworkType.UNMETERED, reboundOneShot.workSpec.constraints.requiredNetworkType)
        assertTrue(reboundOneShot.workSpec.constraints.requiresCharging())
        val upPerInput = reboundPeriodic.workSpec.input
        val upOsInput = reboundOneShot.workSpec.input
        val upPerToken = upPerInput.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        val upOsToken = upOsInput.getLong(ExactOutboxWakeWorker.KEY_REGISTRATION_TOKEN, -1L)
        assertEquals(upPerToken, upOsToken)
        val adUpPer = strictCoord.beginAttempt("strict-upgrade", "acct-s", 0L, upPerToken, isOneShot = false, expectedNetwork = ExactBackgroundNetworkMode.values().first { it.wire == upPerInput.getString(ExactOutboxWakeWorker.KEY_NETWORK) }, expectedCharging = upPerInput.getBoolean(ExactOutboxWakeWorker.KEY_CHARGING, false), expectedSpec = upPerInput.getString(ExactOutboxWakeWorker.KEY_PERIODIC_SPEC), workId = reboundPeriodic.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        strictCoord.finishAttempt("strict-upgrade", adUpPer.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        val adUpOs = strictCoord.beginAttempt("strict-upgrade", "acct-s", 0L, upOsToken, isOneShot = true, expectedNetwork = ExactBackgroundNetworkMode.values().first { it.wire == upOsInput.getString(ExactOutboxWakeWorker.KEY_NETWORK) }, expectedCharging = upOsInput.getBoolean(ExactOutboxWakeWorker.KEY_CHARGING, false), workId = reboundOneShot.id.toString()) as ExactBackgroundCoordinator.AttemptAdmission.Admitted
        strictCoord.finishAttempt("strict-upgrade", adUpOs.attempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        // Transient one-shot strict rebind failure during beginAttempt returns Busy (retryable) without draining.
        coord.requestSync(ExactBackgroundOneShotRequest("strict-upgrade", "acct-s", minDelayMs = 60_000L))
        val preRebindToken = owners.getLong(coord.tokenKey("strict-upgrade"), -1L)
        scheduler.failNextEnqueue = true
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Busy, strictCoord.beginAttempt("strict-upgrade", "acct-s", 0L, preRebindToken, isOneShot = true, expectedNetwork = ExactBackgroundNetworkMode.CONNECTED, expectedCharging = false))
        // Retired retry from prior owner must NOT block new periodic owner's successor promotion!
        coord.requestSync(ExactBackgroundOneShotRequest("retry-takeover", "acct-old", minDelayMs = 0L))
        val oldRtToken = owners.getLong(coord.tokenKey("retry-takeover"), -1L)
        val oldRtAttempt = (coord.beginAttempt("retry-takeover", "acct-old", 0L, oldRtToken, isOneShot = true) as ExactBackgroundCoordinator.AttemptAdmission.Admitted).attempt
        coord.registerSync(request("retry-takeover", "acct-new"))
        // Old revoked attempt settles with RETRY after takeover: must NOT set retryingOneShotKey or block new owner!
        coord.finishAttempt("retry-takeover", oldRtAttempt, ExactBackgroundCoordinator.AttemptCompletion.RETRY)
        val newRtToken = owners.getLong(coord.tokenKey("retry-takeover"), -1L)
        val newRtAttempt = (coord.beginAttempt("retry-takeover", "acct-new", 0L, newRtToken, isOneShot = false) as ExactBackgroundCoordinator.AttemptAdmission.Admitted).attempt
        coord.requestSync(ExactBackgroundOneShotRequest("retry-takeover", "acct-new", minDelayMs = 5_000L))
        coord.finishAttempt("retry-takeover", newRtAttempt, ExactBackgroundCoordinator.AttemptCompletion.DRAINED)
        assertFalse(owners.getBoolean(coord.successorFlagKey("retry-takeover"), false))
        assertEquals(5_000L, scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("retry-takeover")]?.workSpec?.initialDelay)
        strictCoord.registerSync(ExactBackgroundSyncRequest("strict-only", "acct-s", 900_000L))
        val strictToken = owners.getLong(strictCoord.tokenKey("strict-only"), -1L)
        assertEquals(
            ExactBackgroundCoordinator.AttemptAdmission.Rejected,
            strictCoord.beginAttempt("strict-only", "acct-s", 0L, strictToken, isOneShot = false, expectedNetwork = ExactBackgroundNetworkMode.ANY, expectedCharging = false),
        )
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Rejected, strictCoord.beginAttempt("strict-only", "acct-s", 0L, expectedToken = 0L, isOneShot = false))
        assertEquals(ExactBackgroundCoordinator.AttemptAdmission.Rejected, strictCoord.beginAttempt("retired-task", "acct-s", 0L, 1L, isOneShot = false))
        // Reconcile retires removed declaration so later reintroduction cannot reauthorize old worker.
        val retiredCoord = ExactBackgroundCoordinator(app, scheduler, emptyMap(), true, { now.get() })
        retiredCoord.reconcilePendingSuccessors()
        assertNull(owners.getString("account:${ExactBackgroundSession.uniquePeriodicWorkName("strict-only")}", null))
        assertEquals(
            ExactBackgroundCoordinator.AttemptAdmission.Rejected,
            strictCoord.beginAttempt("strict-only", "acct-s", 0L, strictToken, isOneShot = false, expectedNetwork = ExactBackgroundNetworkMode.UNMETERED, expectedCharging = true),
        )

        // 8. Oversized 12 KiB accountId in requestSync fails WorkRequest construction BEFORE mutating prior owner.
        coord.registerSync(request("oversized-guard", "acct-owner"))
        assertThrows(IllegalStateException::class.java) {
            coord.requestSync(ExactBackgroundOneShotRequest("oversized-guard", "x".repeat(12 * 1024), minDelayMs = 0L))
        }
        assertEquals("acct-owner", owners.getString("account:${ExactBackgroundSession.uniquePeriodicWorkName("oversized-guard")}", null))

        // 9. Interrupted unregister withdraws ownership + successor BEFORE first OS cancel (observed at
        //    cancel boundary + thrown second cancel + fresh coordinator reconcile), and unconfirmed
        //    same-account direct one-shots recover via reconcilePendingSuccessors().
        coord.registerSync(request("withdraw-race", "acct-w"))
        coord.markInFlight("withdraw-race", "acct-w", 0L)
        coord.requestSync(ExactBackgroundOneShotRequest("withdraw-race", "acct-w", minDelayMs = 1_000L))
        var sawWithdrawnAtFirstCancel = false
        scheduler.beforeCancel = {
            if (!sawWithdrawnAtFirstCancel) {
                assertNull(owners.getString("account:${ExactBackgroundSession.uniquePeriodicWorkName("withdraw-race")}", null))
                assertFalse(owners.getBoolean(coord.successorFlagKey("withdraw-race"), false))
                sawWithdrawnAtFirstCancel = true
            }
        }
        scheduler.failCancelName = ExactBackgroundSession.uniqueOneShotWorkName("withdraw-race")
        assertThrows(IllegalStateException::class.java) { coord.unregisterSync("withdraw-race") }
        scheduler.beforeCancel = {}
        assertTrue(sawWithdrawnAtFirstCancel)
        ExactBackgroundCoordinator(app, scheduler, clockMs = { now.get() }).reconcilePendingSuccessors()
        assertNull(scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("withdraw-race")])

        owners.edit().putString(coord.oneShotAccountKey("direct-recover"), "acct-r").putLong(coord.oneShotEpochKey("direct-recover"), 0L).putLong(coord.oneShotDueKey("direct-recover"), now.get() + 2_000L).putBoolean(coord.pendingOneShotKey("direct-recover"), true).commit()
        coord.reconcilePendingSuccessors()
        assertNotNull(scheduler.oneShot[ExactBackgroundSession.uniqueOneShotWorkName("direct-recover")])
        assertFalse(owners.getBoolean(coord.pendingOneShotKey("direct-recover"), false))
    }
}
