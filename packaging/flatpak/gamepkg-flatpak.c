/*
 * Flatpak entry point for GamePKG.
 *
 * GamePKG is a host package manager: it builds signed source packages and
 * runs games inside its own bubblewrap sandboxes, and it needs the user's
 * Rust toolchain and display services. Flatpak does not allow nesting user
 * or mount namespaces, so the GUI and CLI run on the host while this small
 * launcher only forwards the request through the Flatpak session portal.
 */
#define _GNU_SOURCE
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int read_app_path(char *out, size_t size) {
    FILE *file = fopen("/.flatpak-info", "r");
    if (file == NULL) {
        return 0;
    }
    char line[4096];
    int found = 0;
    while (fgets(line, sizeof line, file) != NULL) {
        if (strncmp(line, "app-path=", 9) == 0) {
            char *value = line + 9;
            value[strcspn(value, "\r\n")] = '\0';
            if (*value != '\0' && strlen(value) < size) {
                strcpy(out, value);
                found = 1;
            }
            break;
        }
    }
    fclose(file);
    return found;
}

int main(int argc, char **argv) {
    if (getenv("GAMEPKG_FLATPAK_INNER") != NULL) {
        fprintf(stderr, "gamepkg: refusing to launch recursively\n");
        return 1;
    }
    if (getenv("GAMEPKG_FLATPAK") == NULL && access("/.flatpak-info", R_OK) != 0) {
        fprintf(stderr, "gamepkg: this launcher must run inside Flatpak\n");
        return 1;
    }

    char app_path[PATH_MAX];
    if (!read_app_path(app_path, sizeof app_path)) {
        fprintf(stderr, "gamepkg: unable to locate the installed Flatpak files\n");
        return 1;
    }

    const char *base = strrchr(argv[0], '/');
    base = base != NULL ? base + 1 : argv[0];
    const char *tool = strstr(base, "cli") != NULL ? "gamepkg" : "gamepkg-gui";

    char target[PATH_MAX];
    int written = snprintf(target, sizeof target, "%s/bin/%s", app_path, tool);
    if (written < 0 || (size_t)written >= sizeof target) {
        fprintf(stderr, "gamepkg: installed path is too long\n");
        return 1;
    }

    char **spawn = calloc((size_t)argc + 8, sizeof *spawn);
    if (spawn == NULL) {
        fprintf(stderr, "gamepkg: out of memory\n");
        return 1;
    }
    int at = 0;
    spawn[at++] = "flatpak-spawn";
    spawn[at++] = "--host";
    spawn[at++] = "--env=GAMEPKG_FLATPAK=1";
    spawn[at++] = "--env=GAMEPKG_FLATPAK_INNER=1";
    spawn[at++] = target;
    for (int i = 1; i < argc; i++) {
        spawn[at++] = argv[i];
    }
    spawn[at] = NULL;

    execvp(spawn[0], spawn);
    perror("gamepkg: unable to start flatpak-spawn");
    return 1;
}
