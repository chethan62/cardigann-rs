/* Minimal C embedder: compile against include/cardigann.h and link libcardigann.
 *
 *   cc examples/c_demo.c -Iinclude -Ltarget/release -lcardigann -o /tmp/c_demo
 *   LD_LIBRARY_PATH=target/release /tmp/c_demo <definitions-dir|-> [query]
 */
#include "cardigann.h"
#include <stdio.h>
#include <string.h>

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
