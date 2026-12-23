/* cardigann.h — C ABI for the cardigann-rs engine.
 *
 * Conventions
 *   - Strings returned by cardigann_search*, cardigann_audit and
 *     cardigann_runnable_ids are heap-allocated JSON; free them with
 *     cardigann_string_free().
 *   - NULL / -1 means failure; the reason is cardigann_last_error()
 *     (thread-local, valid until the next call on that thread).
 *   - cat may be NULL ("All"); cardigann_search with def_id NULL searches all.
 *
 * Link with either libcardigann.so (cdylib) or libcardigann.a (staticlib).
 * Build: cargo build --release   (target/release/libcardigann.{so,a})
 */
#ifndef CARDIGANN_H
#define CARDIGANN_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct CardigannClient CardigannClient;

/* defs_dir / flaresolverr_url may be NULL (defaults); timeout_secs 0 = default. */
CardigannClient *cardigann_client_new(const char *defs_dir,
                                      const char *flaresolverr_url,
                                      uint64_t timeout_secs);
void cardigann_client_free(CardigannClient *c);

/* Extra link for a definition id, tried before the definition's own links.
 * 0 = ok, -1 = error. */
int cardigann_add_link(CardigannClient *c, const char *def_id, const char *url);

/* Sync definitions (force != 0 refreshes). Returns count on disk or -1. */
int cardigann_sync(CardigannClient *c, int force);

/* JSON array of rows. */
char *cardigann_search(CardigannClient *c, const char *def_id,
                       const char *query, const char *cat);
char *cardigann_search_all(CardigannClient *c, const char *query, const char *cat);

/* JSON: Audit object / array of runnable ids. */
char *cardigann_audit(CardigannClient *c);
char *cardigann_runnable_ids(CardigannClient *c);

void cardigann_string_free(char *s);
const char *cardigann_last_error(void);
const char *cardigann_version(void);

#ifdef __cplusplus
}
#endif

#endif /* CARDIGANN_H */
