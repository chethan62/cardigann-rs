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
int cardigann_remove_link(CardigannClient *c, const char *def_id, const char *url);

/* Per-definition `settings:` override (`{{ .Config.<key> }}`). `value` NULL
 * removes the override; "" masks the definition's default. 0 = ok, -1 = err. */
int cardigann_set_config(CardigannClient *c, const char *def_id,
                         const char *key, const char *value);

/* Exclude (disabled != 0) or include one definition in search_all / the
 * streaming search; single-id search still runs it. 0 = ok, -1 = error. */
int cardigann_set_disabled(CardigannClient *c, const char *def_id, int disabled);

/* JSON array of public definitions with their settings inputs:
 * [{id,name,description,language,categories,settings:[{name,type,label,
 * default,options}]}]. Free with cardigann_string_free. */
char *cardigann_definitions(CardigannClient *c);

/* Sync definitions (force != 0 refreshes). Returns count on disk or -1. */
int cardigann_sync(CardigannClient *c, int force);

/* JSON array of rows. */
char *cardigann_search(CardigannClient *c, const char *def_id,
                       const char *query, const char *cat);
char *cardigann_search_all(CardigannClient *c, const char *query, const char *cat);

/* JSON: Audit object / array of runnable ids. */
char *cardigann_audit(CardigannClient *c);
char *cardigann_runnable_ids(CardigannClient *c);

/* Streaming search (async, callback-based).
 *
 * cardigann_search_stream() returns immediately and runs the search on a
 * worker thread. cb is invoked once per definition (done == 0, with either
 * rows_json or error non-NULL) and once at the end (done == 1, other pointers
 * NULL). def_id NULL/empty streams every runnable definition; otherwise just
 * that one. The callback runs on the worker thread — keep it fast and
 * thread-safe (e.g. post to a queue). cb/user_data must stay valid until
 * cardigann_request_free() returns; that call joins the worker, after which
 * the callback will not run again. */
typedef void (*cardigann_rows_cb)(const char *def_id, const char *rows_json,
                                  const char *error, int done, void *user_data);
typedef struct CardigannRequest CardigannRequest;

CardigannRequest *cardigann_search_stream(CardigannClient *c, const char *def_id,
                                          const char *query, const char *cat,
                                          cardigann_rows_cb cb, void *user_data);
void cardigann_request_cancel(CardigannRequest *req);
void cardigann_request_free(CardigannRequest *req);

void cardigann_string_free(char *s);
const char *cardigann_last_error(void);
const char *cardigann_version(void);

#ifdef __cplusplus
}
#endif

#endif /* CARDIGANN_H */
