/* Minimal C embedder: compile against include/cardigann.h and link libcardigann.
 *
 *   cc examples/c_demo.c -Iinclude -Ltarget/release -lcardigann -o /tmp/c_demo
 *   LD_LIBRARY_PATH=target/release /tmp/c_demo <definitions-dir|-> [query]
 */
#include "cardigann.h"
#include <stdio.h>
#include <string.h>

/* Streaming callback: called on the worker thread, once per definition and
 * once at the end (done != 0). */
static int g_stream_defs = 0, g_stream_rows = 0;
static void on_rows(const char *def_id, const char *rows_json, const char *error,
                    int done, void *ud) {
    (void)ud;
    if (done) {
        printf("stream: done (%d definitions, %d had rows)\n", g_stream_defs, g_stream_rows);
        return;
    }
    g_stream_defs++;
    if (rows_json) {
        g_stream_rows++;
        printf("stream: %s -> %.60s...\n", def_id, rows_json);
    } else {
        printf("stream: %s -> error: %.80s\n", def_id, error ? error : "?");
    }
}

int main(int argc, char **argv) {
    const char *dir = (argc > 1 && strcmp(argv[1], "-") != 0) ? argv[1] : NULL;
    const char *query = argc > 2 ? argv[2] : "ubuntu";
    CardigannClient *c = cardigann_client_new(dir, NULL, 10);
    if (!c) {
        fprintf(stderr, "init: %s\n", cardigann_last_error());
        return 1;
    }
    printf("cardigann %s\n", cardigann_version());

    char *ids = cardigann_runnable_ids(c);
    if (!ids) {
        fprintf(stderr, "runnable_ids: %s\n", cardigann_last_error());
    } else {
        int n = 0;
        for (const char *p = ids; *p; p++) n += (*p == ',');
        printf("runnable definitions: %d (+%.0s)\n", n + 1, "");
        cardigann_string_free(ids);
    }

    if (argc > 3 && strcmp(argv[3], "stream") == 0) {
        CardigannRequest *req = cardigann_search_stream(c, argc > 4 ? argv[4] : NULL, query,
                                                        NULL, on_rows, NULL);
        if (!req) {
            fprintf(stderr, "stream: %s\n", cardigann_last_error());
        } else {
            cardigann_request_free(req); /* joins the worker */
        }
    }

    char *rows = cardigann_search(c, "thepiratebay", query, NULL);
    if (!rows) {
        fprintf(stderr, "search: %s\n", cardigann_last_error());
    } else {
        printf("rows (JSON head): %.140s...\n", rows);
        cardigann_string_free(rows);
    }
    cardigann_client_free(c);
    return 0;
}
