// One short-lived request on the desktop user's accessibility bus.
#include <atspi/atspi.h>
#include <stdio.h>
#include <string.h>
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

int main(int argc, char **argv) {
    if (argc != 2 && argc != 3) return 1;
    guint64 pid = g_ascii_strtoull(argv[1], NULL, 10);
    if (pid == 0 || pid >= G_MAXUINT) return 1;
    alarm(1);
    atspi_set_timeout(200, 500);
    if (atspi_init()) return 1;
    AtspiAccessible *root = atspi_get_desktop(0);
    if (!root) return 1;
    int count = atspi_accessible_get_child_count(root, NULL);
    int budget = 512;
    AtspiAccessible *field = NULL;
    for (int i = 0; i < count && i < 64 && !field; ++i) {
        AtspiAccessible *app = atspi_accessible_get_child_at_index(root, i, NULL);
        if (app && atspi_accessible_get_process_id(app, NULL) == pid)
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
    if (argc == 2) {
        printf("%s\n%s", id, current);
        return 0;
    }
    if (strcmp(argv[2], id)) return 1;
    char value[TEXT_MAX + 1];
    size_t size = fread(value, 1, sizeof(value), stdin);
    if (size > TEXT_MAX || ferror(stdin) || !g_utf8_validate(value, size, NULL)) return 1;
    value[size] = 0;
    return atspi_editable_text_set_text_contents(edit, value, NULL) ? 0 : 1;
}
