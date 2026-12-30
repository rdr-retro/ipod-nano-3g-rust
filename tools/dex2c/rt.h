/* What the translated code needs: objects, memory, exceptions and the types of
 * Java and Android that it touches from inside. */
#pragma once
#include <stddef.h>
#include <stdint.h>

typedef void *Ref;
typedef struct Class Class;
typedef struct { int32_t id; void *code; } IMethod;

/* Every object starts like this. In arrays and strings the data follows. */
typedef struct {
    const Class *cls;
    int32_t length;
#if UINTPTR_MAX > 0xffffffff
    int32_t unused;
#endif
} Object;

enum { K_OBJECT, K_DATA, K_REFS, K_PRIMITIVE };
struct Class {
    const char *name;
    const Class *super;
    uint8_t kind, item_size;
    uint32_t size;
    const Class *item;
    const uint16_t *refs; /* places of the references, 0 = end */
    const Class *const *interfaces;
    void *const *vtable;
    const IMethod *imethods;
    void (*finalize)(Ref);
};

/* Constants have the text right after the length; so do the strings made here. */
#define DATA(o) ((void *)((char *)(o) + offsetof(Object, length) + 4))
#define PAD (sizeof(Object) - offsetof(Object, length) - 4)
#define LOW(o) ((int32_t)(intptr_t)(o))

void *memcpy(void *, const void *, size_t);
void *memmove(void *, const void *, size_t);
void *memset(void *, int, size_t);
int memcmp(const void *, const void *, size_t);
#define HUGE_VAL __builtin_inf()

/* ---- Memory ---- */
void heap_start(void *memory, uint32_t size, void *stack);
Ref new_object(const Class *);
Ref new_array(const Class *, int32_t length);
void collect(void);
Ref string_of(const uint16_t *, int32_t);
Ref string_ascii(const char *);

/* ---- Exceptions ---- */
struct ex { void *jump[8]; struct ex *previous; };
extern struct ex *ex_top;
extern Ref current_exception;
_Noreturn void throw_(Ref);
_Noreturn void throw_new(const Class *, const char *);
_Noreturn void null_pointer(const char *where, int line);
_Noreturn void bad_index(int32_t index, int32_t length, const char *where, int line);
_Noreturn void never(void);
#define ENTER_TRY() struct ex ex; volatile int region = 0; ex.previous = ex_top; ex_top = &ex
#define RETURN(...) do { ex_top = ex.previous; return __VA_ARGS__; } while (0)
static inline Ref caught(void) { return current_exception; }

static inline Ref nn_(Ref o, const char *where, int line)
{
    if (__builtin_expect(!o, 0)) null_pointer(where, line);
    return o;
}
#define NN(o) nn_(o, __func__, __LINE__)
#define LEN(o) (((Object *)NN(o))->length)
static inline int32_t in_(Ref a, int32_t i, const char *where, int line)
{
    int32_t n = ((Object *)nn_(a, where, line))->length;
    if (__builtin_expect((uint32_t)i >= (uint32_t)n, 0)) bad_index(i, n, where, line);
    return i;
}
#define AT(type, a, i) (((type *)DATA(a))[in_(a, i, __func__, __LINE__)])

int is(Ref, const Class *);
void bad_cast(Ref, const Class *);
#define CAST(o, c) do { if ((o) && !is(o, c)) bad_cast(o, c); } while (0)
void *interface_method(Ref, int32_t id);
#define INIT(c) do { if (!inited_##c) init_##c(); } while (0)

/* ---- Numbers ---- */
static inline float I2F(int32_t i) { union { int32_t i; float f; } u = {.i = i}; return u.f; }
static inline double J2D(int64_t j) { union { int64_t j; double d; } u = {.j = j}; return u.d; }
static inline int32_t F2BITS(float f) { union { float f; int32_t i; } u = {.f = f}; return u.i; }
static inline int64_t D2BITS(double d) { union { double d; int64_t j; } u = {.d = d}; return u.j; }
int32_t D2I(double);
int64_t D2J(double);
static inline int32_t F2I(float f) { return D2I(f); }
static inline int64_t F2J(float f) { return D2J(f); }
double FMOD(double, double);
int32_t DIVI(int32_t, int32_t);
int32_t REMI(int32_t, int32_t);
int64_t DIVJ(int64_t, int64_t);
int64_t REMJ(int64_t, int64_t);

/* ---- Types used from inside ---- */
struct X_Object { Object h; };
struct X_Activity { Object h; };
struct X_SurfaceView { Object h; Ref context; };
struct X_Thread { Object h; };
struct X_HashMap { Object h; Ref keys, values; int32_t count; };
struct X_Configuration { Object h; Ref locale; };
struct X_BitmapFactory_Options { Object h; Ref inPreferredConfig; int8_t inScaled; };
struct X_Paint_FontMetrics { Object h; float top, ascent, descent, bottom, leading; };
struct X_Rect { Object h; int32_t left, top, right, bottom; };

extern const Class K_java_lang_Object, K_java_lang_String, K_java_lang_Exception;
extern const Class K_java_lang_RuntimeException, K_java_lang_Throwable;
extern Ref *const static_roots[];
