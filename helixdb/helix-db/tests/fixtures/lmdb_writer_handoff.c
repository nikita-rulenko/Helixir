/* Diagnostic-only interleaving fixture. Never compiled into the engine.
 * Use the real LMDB API and allocator. At the exact writer-unlock boundary,
 * model a waiting successor acquiring and reusing env->me_txn0. A free aimed
 * at that successor is counted, not executed, so the positive control fails
 * deterministically without corrupting the heap or producing a core dump.
 */
#define _GNU_SOURCE 1
#include <pthread.h>
#include <semaphore.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

static int fixture_mutex_unlock(pthread_mutex_t *mutex);
static int fixture_sem_post(sem_t *semaphore);
static void fixture_free(void *pointer);

#define pthread_mutex_unlock fixture_mutex_unlock
#define sem_post fixture_sem_post
#define free fixture_free
#include HELIXIR_LMDB_SOURCE
#include "midl.c"
#undef free
#undef sem_post
#undef pthread_mutex_unlock

static MDB_env *fixture_env;
static MDB_txn *successor;
static MDB_dbi fixture_db;
static void *predecessor_spill;
static void *successor_spill;
static unsigned predecessor_frees;
static unsigned successor_frees;
static unsigned handoffs;
static unsigned arm_handoff;
static unsigned lock_was_released_too_soon;
static unsigned successor_remap_pages;

static void check(int condition, const char *message)
{
	if (!condition) {
		fprintf(stderr, "lifecycle fixture: %s\n", message);
		exit(43);
	}
}

static void put(MDB_txn *txn, const char *name)
{
	MDB_val key = {strlen(name), (void *)name};
	MDB_val value = {2, "ok"};
	check(mdb_put(txn, fixture_db, &key, &value, 0) == 0, "synthetic put");
}

static void handoff(void)
{
	if (!arm_handoff)
		return;
	arm_handoff = 0;
	handoffs++;
	lock_was_released_too_soon = predecessor_frees != 1;
	check(mdb_txn_begin(fixture_env, NULL, 0, &successor) == 0, "successor begin");
	check(successor == fixture_env->me_txn0, "reuse the actual root transaction");
	successor->mt_spill_pgs = mdb_midl_alloc(4);
	check(successor->mt_spill_pgs != NULL, "successor empty spill list");
	successor_spill = successor->mt_spill_pgs - 1;
	put(successor, "successor");
#if MDB_RPAGE_CACHE
	if (MDB_REMAPPING(fixture_env->me_flags))
		successor_remap_pages = successor->mt_rpages[0].mid;
#endif
}

static int fixture_mutex_unlock(pthread_mutex_t *mutex)
{
	int is_writer = 0;
#if !defined(MDB_USE_POSIX_SEM) && !defined(MDB_USE_SYSV_SEM)
	if (fixture_env && fixture_env->me_txns)
		is_writer = mutex == fixture_env->me_wmutex;
#endif
	int result = pthread_mutex_unlock(mutex);
	if (is_writer && result == 0)
		handoff();
	return result;
}

static int fixture_sem_post(sem_t *semaphore)
{
	int is_writer = 0;
#ifdef MDB_USE_POSIX_SEM
	if (fixture_env && fixture_env->me_txns)
		is_writer = semaphore == fixture_env->me_wmutex;
#endif
	int result = sem_post(semaphore);
	if (is_writer && result == 0)
		handoff();
	return result;
}

static void fixture_free(void *pointer)
{
	if (pointer && pointer == successor_spill) {
		successor_frees++;
		/* Never let the positive control actually double-free a block. */
		if (arm_handoff == 0 && handoffs)
			return;
	}
	if (pointer && pointer == predecessor_spill)
		predecessor_frees++;
	free(pointer);
}

int main(int argc, char **argv)
{
	check(argc == 3, "expected datastore path and lifecycle mode");
	alarm(10);
	const int aborting = strstr(argv[2], "abort") != NULL;
	const unsigned flags = strstr(argv[2], "remap") ? MDB_REMAP_CHUNKS : 0;
	check(mdb_env_create(&fixture_env) == 0, "environment create");
	check(mdb_env_set_mapsize(fixture_env, 16 * 1024 * 1024) == 0, "bounded map");
	check(mdb_env_set_maxdbs(fixture_env, 4) == 0, "bounded databases");
	check(mdb_env_open(fixture_env, argv[1], flags, 0600) == 0, "environment open");
	MDB_txn *txn;
	check(mdb_txn_begin(fixture_env, NULL, 0, &txn) == 0, "setup begin");
	check(mdb_dbi_open(txn, "fixture", MDB_CREATE, &fixture_db) == 0, "setup database");
	check(mdb_txn_commit(txn) == 0, "setup commit");
	check(mdb_txn_begin(fixture_env, NULL, 0, &txn) == 0, "predecessor begin");
	put(txn, "predecessor");
	/* A valid, empty spill list makes ownership observable independent of a
	 * machine-dependent spill threshold. The production code is unmodified.
	 */
	txn->mt_spill_pgs = mdb_midl_alloc(4);
	check(txn->mt_spill_pgs != NULL, "predecessor empty spill list");
	predecessor_spill = txn->mt_spill_pgs - 1;
	arm_handoff = 1;
	if (aborting)
		mdb_txn_abort(txn);
	else
		check(mdb_txn_commit(txn) == 0, "predecessor commit");
	check(handoffs == 1, "one root writer handoff");
	if (lock_was_released_too_soon || predecessor_frees != 1 || successor_frees) {
		printf("ownership_violation predecessor_frees=%u successor_frees=%u\n",
			predecessor_frees, successor_frees);
		/* The deliberately broken transaction must not be reused for cleanup.
		 * Release only this disposable environment's named IPC resources; the
		 * process exit reclaims its private memory and file descriptors.
		 */
#ifdef MDB_USE_POSIX_SEM
		sem_unlink(MUTEXNAME(fixture_env, 'r'));
		sem_unlink(MUTEXNAME(fixture_env, 'w'));
#endif
		return 42;
	}
#if MDB_RPAGE_CACHE
	if (MDB_REMAPPING(fixture_env->me_flags))
		check(successor->mt_rpages[0].mid == successor_remap_pages,
			"predecessor must not clear successor remap state");
#endif
	/* Resume normal cleanup, then prove the successor can commit and reopen. */
	successor_spill = NULL;
	predecessor_spill = NULL;
	check(mdb_txn_commit(successor) == 0, "successor commit");
	mdb_env_close(fixture_env);
	fixture_env = NULL;
	check(mdb_env_create(&fixture_env) == 0, "reopen create");
	check(mdb_env_set_maxdbs(fixture_env, 4) == 0, "reopen databases");
	check(mdb_env_open(fixture_env, argv[1], flags, 0600) == 0, "reopen");
	check(mdb_txn_begin(fixture_env, NULL, MDB_RDONLY, &txn) == 0, "reopen read");
	check(mdb_dbi_open(txn, "fixture", 0, &fixture_db) == 0, "reopen database");
	MDB_val key = {9, "successor"}, value;
	check(mdb_get(txn, fixture_db, &key, &value) == 0, "successor persisted");
	check(value.mv_size == 2 && memcmp(value.mv_data, "ok", 2) == 0, "successor value");
	key.mv_data = "predecessor";
	key.mv_size = 11;
	check(mdb_get(txn, fixture_db, &key, &value) == (aborting ? MDB_NOTFOUND : 0),
		"predecessor commit versus abort semantics");
	mdb_txn_abort(txn);
	mdb_env_close(fixture_env);
	fixture_env = NULL;
	puts("ownership_ok successor_persisted");
	return 0;
}
