// Query one editor's private accessibility bus. The broker passes only its
// listening socket, bound outside the application's mount namespace, as FD 3.
#define _GNU_SOURCE
#include <atspi/atspi.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

enum { TEXT_MAX = 4096, NO_FIELD = 3 };

// Limit work even if an application supplies a recursive or enormous tree.
static AtspiAccessible *find_field(AtspiAccessible *node, int depth, int *budget) {
    if (!node || depth == 0 || *budget <= 0) return NULL;
    --*budget;
    AtspiRole role = atspi_accessible_get_role(node, NULL);
    if (role == ATSPI_ROLE_PASSWORD_TEXT) return NULL;
    if (role == ATSPI_ROLE_TEXT || role == ATSPI_ROLE_ENTRY) {
        AtspiStateSet *states = atspi_accessible_get_state_set(node);
        gboolean editable = states &&
            atspi_state_set_contains(states, ATSPI_STATE_EDITABLE) &&
            atspi_state_set_contains(states, ATSPI_STATE_FOCUSED) &&
            atspi_state_set_contains(states, ATSPI_STATE_SHOWING);
        g_clear_object(&states);
        if (editable) return g_object_ref(node);
    }
    int count = atspi_accessible_get_child_count(node, NULL);
    for (int i = 0; i < count && i < 256 && *budget > 0; ++i) {
        AtspiAccessible *child = atspi_accessible_get_child_at_index(node, i, NULL);
        AtspiAccessible *field = find_field(child, depth - 1, budget);
        g_clear_object(&child);
        if (field) return field;
    }
    return NULL;
}

static int query(const char *path) {
    atspi_set_timeout(200, 500);
    if (atspi_init()) return 1;
    AtspiAccessible *root = atspi_get_desktop(0);
    if (!root) return 1;
    int count = atspi_accessible_get_child_count(root, NULL);
    int budget = 512;
    AtspiAccessible *field = NULL;
    for (int i = 0; i < count && i < 64 && !field; ++i) {
        AtspiAccessible *app = atspi_accessible_get_child_at_index(root, i, NULL);
        // Mousepad runs as PID 1 in this namespace.
        if (app && atspi_accessible_get_process_id(app, NULL) == 1)
            field = find_field(app, 24, &budget);
        g_clear_object(&app);
    }
    if (!field) return NO_FIELD;
    AtspiObject *obj = ATSPI_OBJECT(field);
    if (!obj->app || !obj->app->bus_name || !obj->path) return 1;
    gchar *id = g_strdup_printf("%s%s", obj->app->bus_name, obj->path);
    if (strlen(id) > 512 || strchr(id, '\n')) return 1;
    AtspiText *text = atspi_accessible_get_text_iface(field);
    AtspiEditableText *edit = atspi_accessible_get_editable_text_iface(field);
    if (!text || !edit) return NO_FIELD;
    // Never offer a whole-field update on a truncated document.
    int length = atspi_text_get_character_count(text, NULL);
    if (length < 0 || length > TEXT_MAX) return NO_FIELD;
    gchar *current = atspi_text_get_text(text, 0, length, NULL);
    if (!current || strlen(current) > TEXT_MAX) return NO_FIELD;
    if (!*path) {
        printf("R%s\n%s", id, current);
        return 0;
    }
    if (strcmp(path, id)) return 1;
    char value[TEXT_MAX + 1];
    size_t size = fread(value, 1, sizeof(value), stdin);
    if (size > TEXT_MAX || ferror(stdin) || !g_utf8_validate(value, size, NULL)) return 1;
    value[size] = 0;
    if (!atspi_editable_text_set_text_contents(edit, value, NULL)) return 1;
    putchar('W');
    return 0;
}

int main(void) {
    signal(SIGCHLD, SIG_IGN);
    for (;;) {
        int peer = accept4(3, NULL, NULL, SOCK_CLOEXEC);
        if (peer < 0) return 1;
        struct ucred cred;
        socklen_t size = sizeof(cred);
        if (!getsockopt(peer, SOL_SOCKET, SO_PEERCRED, &cred, &size) &&
            size == sizeof(cred) && cred.uid == 1001 && fork() == 0) {
            alarm(1);
            close(3);
            if (dup2(peer, 0) < 0 || dup2(peer, 1) < 0) return 1;
            close(peer);
            char line[514];
            if (!fgets(line, sizeof(line), stdin)) return 1;
            char *end = strchr(line, '\n');
            if (!end) return 1;
            *end = 0;
            int rc = query(line);
            if (rc == NO_FIELD) putchar('N');
            return rc;
        }
        close(peer);
    }
}
