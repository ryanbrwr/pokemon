#ifndef PAC_GAME_H
#define PAC_GAME_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* All returned JSON strings are owned by the caller. Free them using pac_sim_free.
 * Errors are {"error":"..."}. Use a game handle only on its creating thread. */
char *pac_game_new(const char *config_json); /* {"handle": integer} */
char *pac_game_step(uint64_t handle, const char *step_json); /* snapshot or null */
char *pac_game_snapshot(uint64_t handle);
char *pac_game_random(uint64_t handle); /* next random number */
char *pac_game_next_uuid(uint64_t handle); /* next deterministic UUID */
char *pac_game_sync_uuid(uint64_t handle, uint32_t counter); /* absolute counter, returns null */
char *pac_game_policy_state(uint64_t handle); /* room fields without player models */
char *pac_game_next_timer_delay(uint64_t handle); /* milliseconds, or null for no active timer */
char *pac_game_policy_observation(uint64_t handle, const char *player); /* NULL for all seats */
char *pac_game_status(uint64_t handle); /* RNG/UUID, completion and unsupported features */
uint32_t pac_game_free(uint64_t handle); /* 1 on success, 0 for an unknown handle */
char *pac_game_run(const char *config_json, const char *log_jsonl); /* snapshot array */
void pac_sim_free(char *value);

#ifdef __cplusplus
}
#endif

#endif
