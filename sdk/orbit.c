/* Пример: предмет летает по кругу. Сборка: cl /LD orbit.c   или   clang -shared -o orbit.dll orbit.c */
#include "forge.h"
#include <math.h>
#include <stdlib.h>

static const ForgeApi *forge;
typedef struct { int64_t entity; float from[3], time; } Orbit;

static void *create(int64_t entity, const char *params) {
    Orbit *o = calloc(1, sizeof *o);
    (void)params;
    o->entity = entity;
    forge->get_pos(entity, o->from);
    forge->log(0, "плагин на C работает");
    return o;
}
static void update(void *self, float dt) {
    Orbit *o = self;
    o->time += dt;
    float p[3] = { o->from[0] + cosf(o->time) * 2.0f, o->from[1], o->from[2] + sinf(o->time) * 2.0f };
    forge->set_pos(o->entity, p);
}
static const ForgeBehaviour table = { FORGE_VERSION, create, 0, update, free };
const ForgeBehaviour *forge_plugin(const ForgeApi *api) { forge = api; return &table; }
