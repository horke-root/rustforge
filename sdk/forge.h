/* Нативный плагин Forge: любая DLL с одной функцией forge_plugin.
   Подключение: компонент «Скрипт» с файлом plugin.dll (Linux: .so, macOS: .dylib).
   Все строки UTF-8. Все вызовы приходят из главного потока. Плагин работает с полными правами программы. */
#ifndef FORGE_H
#define FORGE_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
#ifdef _WIN32
#define FORGE_EXPORT __declspec(dllexport)
#else
#define FORGE_EXPORT __attribute__((visibility("default")))
#endif
#define FORGE_VERSION 1

typedef struct ForgeApi {
    uint32_t version, size;          /* новые поля добавляются только в конец: size говорит, что уже есть */
    /* Любое действие движка: call("push", "[ид, [0, 5, 0]]"). Ответ JSON, при ошибке начинается с «!».
       Строка живёт до следующего вызова call. */
    const char *(*call)(const char *name, const char *args_json);
    int  (*get_pos)(int64_t entity, float out[3]);
    int  (*set_pos)(int64_t entity, const float pos[3]);
    void (*log)(int level, const char *text);   /* 0 обычное, 1 внимание, 2 ошибка */
} ForgeApi;

typedef struct ForgeBehaviour {
    uint32_t version;                                            /* FORGE_VERSION */
    void *(*create)(int64_t entity, const char *params_json);
    const char *(*event)(void *self, const char *name, const char *arg_json); /* можно NULL */
    void (*update)(void *self, float dt);                        /* можно NULL */
    void (*drop)(void *self);                                    /* можно NULL */
} ForgeBehaviour;

FORGE_EXPORT const ForgeBehaviour *forge_plugin(const ForgeApi *api);
#ifdef __cplusplus
}
#endif
#endif
