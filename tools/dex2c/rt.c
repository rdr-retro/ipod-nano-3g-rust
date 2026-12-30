/* Memory, exceptions, java.lang and java.util for the translated code. */
#include "game.h"
#include "plat.h"

#define CLASS(id, java, sup, ...) const Class K_##id = {.name = java, .super = sup, __VA_ARGS__}
#define NAME(n) n

CLASS(java_lang_Object, "Ljava/lang/Object;", 0, .size = sizeof(Object));
CLASS(java_lang_String, "Ljava/lang/String;", &K_java_lang_Object, .kind = K_DATA, .item_size = 2);
static const Class K_items = {.name = "[items", .super = &K_java_lang_Object, .kind = K_REFS, .item_size = sizeof(Ref)};

/* ---- Heap: mark and sweep. Objects found from the C stack are guesses. ---- */

typedef struct Span { const Class *none; uint32_t size; struct Span *next; } Span;
#define GRAIN 16u
static char *heap, *heap_end, *stack_base;
static uint32_t *starts, *marks;
static Span *spans;
static uint32_t heap_free, since_collect;
#define MARK_MAX 16384
static Ref mark_stack[MARK_MAX];
static int mark_count, mark_overflow;

#define BIT(map, p) (map[((char *)(p) - heap) / GRAIN / 32] >> (((char *)(p) - heap) / GRAIN % 32) & 1)
#define SET(map, p) (map[((char *)(p) - heap) / GRAIN / 32] |= 1u << (((char *)(p) - heap) / GRAIN % 32))
#define CLEAR(map, p) (map[((char *)(p) - heap) / GRAIN / 32] &= ~(1u << (((char *)(p) - heap) / GRAIN % 32)))

void heap_start(void *memory, uint32_t size, void *stack)
{
    uint32_t map = size / GRAIN / 8 + 4 & ~3u;
    memset(memory, 0, 2 * map);
    starts = memory;
    marks = (uint32_t *)((char *)memory + map);
    heap = (char *)(((uintptr_t)memory + 2 * map + 31) & ~(uintptr_t)31);
    heap_end = heap + (((char *)memory + size - heap) & ~(ptrdiff_t)31);
    stack_base = stack;
    spans = (Span *)heap;
    *spans = (Span){0, heap_end - heap, 0};
    heap_free = spans->size;
    since_collect = 0;
}

/* A free span has to fit in the place of any object */
static uint32_t rounded(uint32_t n) { return n < 2 * GRAIN ? 2 * GRAIN : (n + GRAIN - 1) & ~(GRAIN - 1); }
static uint32_t size_of(Object *o)
{
    const Class *c = o->cls;
    uint32_t n = c->kind == K_OBJECT ? c->size : offsetof(Object, length) + 4 + PAD + (uint32_t)c->item_size * o->length;
    return rounded(n);
}

static void mark(Ref r)
{
    char *p = r;
    if (p < heap || p >= heap_end || ((uintptr_t)p & (GRAIN - 1)) || !BIT(starts, p) || BIT(marks, p))
        return;
    SET(marks, p);
    if (((Object *)p)->cls->kind == K_DATA)
        return;
    if (mark_count < MARK_MAX) mark_stack[mark_count++] = p;
    else mark_overflow = 1;
}

static void mark_inside(Object *o)
{
    const Class *c = o->cls;
    if (c->kind == K_REFS) {
        Ref *items = DATA(o);
        for (int i = 0; i < o->length; i++) mark(items[i]);
        return;
    }
    for (; c; c = c->super)
        for (const uint16_t *r = c->refs; r && *r; r++) mark(*(Ref *)((char *)o + *r));
}

static void drain(void)
{
    while (mark_count) mark_inside(mark_stack[--mark_count]);
}

extern Ref runtime_roots[];
extern const int runtime_root_count;

static __attribute__((noinline, no_sanitize("address", "undefined"))) void mark_all(void)
{
    Ref here = 0;
    __builtin_unwind_init(); /* registers to the stack */
    for (Ref *p = (Ref *)((uintptr_t)&here & ~(uintptr_t)(sizeof(Ref) - 1)); (char *)p < stack_base; p++) mark(*p);
    for (Ref *const *r = static_roots; *r; r++) mark(**r);
    for (int i = 0; i < runtime_root_count; i++) mark(runtime_roots[i]);
    mark(current_exception);
    drain();
    while (mark_overflow) {
        mark_overflow = 0;
        for (char *p = heap; p < heap_end;) {
            Object *o = (Object *)p;
            if (!o->cls) { p += ((Span *)p)->size; continue; }
            if (BIT(marks, p) && o->cls->kind != K_DATA) { mark_inside(o); drain(); }
            p += size_of(o);
        }
    }
}

void collect(void)
{
    mark_all();
    Span **link = &spans, *last = 0;
    heap_free = 0;
    for (char *p = heap; p < heap_end;) {
        Object *o = (Object *)p;
        uint32_t n = o->cls ? size_of(o) : ((Span *)p)->size;
        if (o->cls && BIT(marks, p)) {
            CLEAR(marks, p);
            last = 0;
        } else {
            if (o->cls) {
                for (const Class *c = o->cls; c; c = c->super) if (c->finalize) c->finalize(o);
                CLEAR(starts, p);
            }
            heap_free += n;
            if (last) last->size += n;
            else { last = (Span *)p; last->none = 0; last->size = n; *link = last; link = &last->next; }
        }
        p += n;
    }
    *link = 0;
    since_collect = 0;
}

static Ref allocate(const Class *c, uint32_t bytes, int32_t length)
{
    bytes = rounded(bytes);
    if (since_collect > 1500000) collect();
    for (int attempt = 0; attempt < 2; attempt++) {
        for (Span **link = &spans; *link; link = &(*link)->next) {
            Span *s = *link;
            if (s->size < bytes) continue;
            uint32_t left = s->size - bytes;
            /* A span needs room for its own data */
            if (left && left < 2 * GRAIN) continue;
            Span *next = s->next;
            if (left) {
                Span *rest = (Span *)((char *)s + bytes);
                rest->none = 0; rest->size = left; rest->next = next;
                *link = rest;
            } else *link = next;
            memset(s, 0, bytes);
            ((Object *)s)->cls = c;
            ((Object *)s)->length = length;
            SET(starts, s);
            heap_free -= bytes; since_collect += bytes;
            return s;
        }
        collect();
    }
    plat_fatal("out of memory for objects", c->name, bytes);
}

Ref new_object(const Class *c) { return allocate(c, c->size, 0); }

Ref new_array(const Class *c, int32_t n)
{
    if (n < 0) throw_new(&K_java_lang_RuntimeException, "NegativeArraySize");
    uint32_t bytes = offsetof(Object, length) + 4 + PAD + (uint32_t)c->item_size * n;
    return allocate(c, bytes, n);
}

/* ---- Exceptions ---- */

struct ex *ex_top;
Ref current_exception;
struct X_Exception { Object h; Ref message; };
static const uint16_t refs_exception[] = {offsetof(struct X_Exception, message), 0};
#define EXCEPTION(id, java, sup) CLASS(id, java, sup, .size = sizeof(struct X_Exception))
CLASS(java_lang_Throwable, "Ljava/lang/Throwable;", &K_java_lang_Object, .size = sizeof(struct X_Exception), .refs = refs_exception);
EXCEPTION(java_lang_Exception, "Ljava/lang/Exception;", &K_java_lang_Throwable);
EXCEPTION(java_lang_RuntimeException, "Ljava/lang/RuntimeException;", &K_java_lang_Exception);
EXCEPTION(java_lang_IllegalArgumentException, "Ljava/lang/IllegalArgumentException;", &K_java_lang_RuntimeException);
EXCEPTION(java_lang_InterruptedException, "Ljava/lang/InterruptedException;", &K_java_lang_Exception);
EXCEPTION(java_io_IOException, "Ljava/io/IOException;", &K_java_lang_Exception);
EXCEPTION(java_lang_OutOfMemoryError, "Ljava/lang/OutOfMemoryError;", &K_java_lang_Throwable);

void throw_(Ref e)
{
    current_exception = NN(e);
    if (!ex_top) {
        Ref m = ((struct X_Exception *)e)->message;
        static char text[80];
        int n = 0;
        if (m) for (; n < 79 && n < LEN(m); n++) text[n] = ((uint16_t *)DATA(m))[n];
        text[n] = 0;
        plat_fatal("uncaught exception", ((Object *)e)->cls->name, 0);
    }
    __builtin_longjmp(ex_top->jump, 1);
}
void throw_new(const Class *c, const char *message)
{
    Ref e = new_object(c);
    ((struct X_Exception *)e)->message = string_ascii(message);
    throw_(e);
}
void null_pointer(const char *where, int line)
{
    if (!ex_top) plat_fatal("null reference", where, line);
    plat_log("null reference", where, line);
    throw_new(&K_java_lang_RuntimeException, "NullPointer");
}
void bad_index(int32_t i, int32_t n, const char *where, int line)
{
    if (!ex_top) plat_fatal("index out of range", where, line);
    plat_log("index out of range", where, i);
    throw_new(&K_java_lang_RuntimeException, "ArrayIndexOutOfBounds");
}
void never(void) { plat_fatal("abstract method", "", 0); }
Ref N_Exception_getMessage__V(Ref e) { return ((struct X_Exception *)e)->message; }
Ref N_Exception_toString__V(Ref e) { return ((struct X_Exception *)e)->message; }
Ref N_IllegalArgumentException_getMessage__V(Ref e) { return ((struct X_Exception *)e)->message; }
Ref N_OutOfMemoryError_getMessage__V(Ref e) { return ((struct X_Exception *)e)->message; }
void N_Exception_printStackTrace__V(Ref e) { }
void N_InterruptedException_printStackTrace__V(Ref e) { }

/* Arrays made by Array.newInstance have their own descriptions */
static int fits(const Class *c, const Class *want)
{
    if (c == want || want == &K_java_lang_Object) return 1;
    if (c->kind != want->kind) return 0;
    if (c->kind == K_DATA) return c->item_size == want->item_size && c != &K_java_lang_String && want != &K_java_lang_String;
    if (c->kind == K_REFS) return !c->item || !want->item || fits(c->item, want->item);
    for (; c; c = c->super) {
        if (c == want) return 1;
        for (const Class *const *i = c->interfaces; i && *i; i++) if (*i == want) return 1;
    }
    return 0;
}

int is(Ref o, const Class *want)
{
    if (!o) return 0;
    if (((Object *)o)->cls->kind != K_OBJECT) return fits(((Object *)o)->cls, want);
    for (const Class *c = ((Object *)o)->cls; c; c = c->super) {
        if (c == want) return 1;
        for (const Class *const *i = c->interfaces; i && *i; i++) if (*i == want) return 1;
    }
    return 0;
}
void bad_cast(Ref o, const Class *c) { plat_fatal("bad cast", ((Object *)o)->cls->name, 0); }

void *interface_method(Ref o, int32_t id)
{
    for (const Class *c = ((Object *)NN(o))->cls; c; c = c->super)
        for (const IMethod *m = c->imethods; m && m->code; m++) if (m->id == id) return m->code;
    plat_fatal("no interface method", ((Object *)o)->cls->name, id);
}

/* ---- Numbers ---- */

int32_t D2I(double d) { return d != d ? 0 : d >= 2147483647.0 ? INT32_MAX : d <= -2147483648.0 ? INT32_MIN : (int32_t)d; }
int64_t D2J(double d) { return d != d ? 0 : d >= 9.2233720368547758e18 ? INT64_MAX : d <= -9.2233720368547758e18 ? INT64_MIN : (int64_t)d; }
double FMOD(double a, double b)
{
    if (b == 0 || a != a) return 0.0 / 0.0;
    double q = a / b;
    return a - b * (double)D2J(q);
}
static void zero_(void) { throw_new(&K_java_lang_RuntimeException, "DivideByZero"); }
int32_t DIVI(int32_t a, int32_t b) { if (!b) zero_(); return b == -1 ? (int32_t)-(uint32_t)a : a / b; }
int32_t REMI(int32_t a, int32_t b) { if (!b) zero_(); return b == -1 ? 0 : a % b; }
int64_t DIVJ(int64_t a, int64_t b) { if (!b) zero_(); return b == -1 ? (int64_t)-(uint64_t)a : a / b; }
int64_t REMJ(int64_t a, int64_t b) { if (!b) zero_(); return b == -1 ? 0 : a % b; }

double N_Math_abs__D(double d) { return d < 0 ? -d : d; }
int32_t N_Math_abs__I(int32_t i) { return i < 0 ? -(uint32_t)i : i; }
int32_t N_Math_max__I_I(int32_t a, int32_t b) { return a > b ? a : b; }
int32_t N_Math_min__I_I(int32_t a, int32_t b) { return a < b ? a : b; }

/* Taylor series between -pi/4 and pi/4 */
static double sin_part(double x)
{
    double y = x * x;
    return x * (1 + y * (-1.0 / 6 + y * (1.0 / 120 + y * (-1.0 / 5040 + y * (1.0 / 362880 - y * (1.0 / 39916800))))));
}
static double cos_part(double x)
{
    double y = x * x;
    return 1 + y * (-0.5 + y * (1.0 / 24 + y * (-1.0 / 720 + y * (1.0 / 40320 - y * (1.0 / 3628800)))));
}
static double sine(double x, int quarter)
{
    int64_t q = D2J(x * 0.63661977236758134308 + (x < 0 ? -0.5 : 0.5));
    x -= (double)q * 1.57079632679489661923;
    switch ((q + quarter) & 3) {
    case 0: return sin_part(x);
    case 1: return cos_part(x);
    case 2: return -sin_part(x);
    default: return -cos_part(x);
    }
}
double N_Math_sin__D(double x) { return sine(x, 0); }
double N_Math_cos__D(double x) { return sine(x, 1); }
double N_Math_sqrt__D(double x)
{
    if (!(x > 0)) return x == 0 ? 0 : 0.0 / 0.0;
    /* Half the exponent is a good start; Newton does the rest */
    double y = J2D((D2BITS(x) >> 1) + 0x1ff8000000000000LL);
    for (int i = 0; i < 4; i++) y = 0.5 * (y + x / y);
    return y;
}

/* ---- Strings ---- */

#define U16(s) ((uint16_t *)DATA(s))
Ref string_of(const uint16_t *text, int32_t n)
{
    Ref s = new_array(&K_java_lang_String, n);
    if (n) memcpy(DATA(s), text, 2 * n);
    return s;
}
Ref string_ascii(const char *t)
{
    int n = 0;
    while (t[n]) n++;
    Ref s = new_array(&K_java_lang_String, n);
    for (int i = 0; i < n; i++) U16(s)[i] = (uint8_t)t[i];
    return s;
}
static int same_text(Ref a, Ref b) { return LEN(a) == LEN(b) && !memcmp(DATA(a), DATA(b), 2 * LEN(a)); }

int32_t N_String_length__V(Ref s) { return LEN(s); }
int32_t N_String_charAt__I(Ref s, int32_t i) { return AT(uint16_t, s, i); }
int32_t N_String_equals__Object(Ref a, Ref b) { return a == b || (is(b, &K_java_lang_String) && same_text(a, b)); }
Ref N_String_concat__String(Ref a, Ref b)
{
    Ref s = new_array(&K_java_lang_String, LEN(a) + LEN(b));
    memcpy(DATA(s), DATA(a), 2 * LEN(a));
    memcpy(U16(s) + LEN(a), DATA(b), 2 * LEN(b));
    return s;
}
int32_t N_String_indexOf__I_I(Ref s, int32_t c, int32_t i)
{
    for (i = i < 0 ? 0 : i; i < LEN(s); i++) if (U16(s)[i] == c) return i;
    return -1;
}
int32_t N_String_indexOf__I(Ref s, int32_t c) { return N_String_indexOf__I_I(s, c, 0); }
int32_t N_String_indexOf__String_I(Ref s, Ref t, int32_t i)
{
    for (i = i < 0 ? 0 : i; i + LEN(t) <= LEN(s); i++) if (!memcmp(U16(s) + i, DATA(t), 2 * LEN(t))) return i;
    return -1;
}
int32_t N_String_indexOf__String(Ref s, Ref t) { return N_String_indexOf__String_I(s, t, 0); }
int32_t N_String_lastIndexOf__I_I(Ref s, int32_t c, int32_t i)
{
    for (i = i >= LEN(s) ? LEN(s) - 1 : i; i >= 0; i--) if (U16(s)[i] == c) return i;
    return -1;
}
int32_t N_String_lastIndexOf__I(Ref s, int32_t c) { return N_String_lastIndexOf__I_I(s, c, INT32_MAX); }
Ref N_String_replace__C_C(Ref s, int32_t a, int32_t b)
{
    Ref t = string_of(DATA(s), LEN(s));
    for (int i = 0; i < LEN(t); i++) if (U16(t)[i] == a) U16(t)[i] = b;
    return t;
}
Ref N_String_substring__I_I(Ref s, int32_t a, int32_t b)
{
    if (a < 0 || b > LEN(s) || a > b) throw_new(&K_java_lang_RuntimeException, "StringIndexOutOfBounds");
    Ref t = new_array(&K_java_lang_String, b - a); /* s cannot move */
    memcpy(DATA(t), U16(s) + a, 2 * (b - a));
    return t;
}
Ref N_String_substring__I(Ref s, int32_t a) { return N_String_substring__I_I(s, a, LEN(s)); }
static Ref recase(Ref s, int from, int to, int d)
{
    Ref t = string_of(DATA(s), LEN(s));
    for (int i = 0; i < LEN(t); i++) {
        int c = U16(t)[i];
        if ((c >= from && c <= from + 25) || (c >= to + 128 && c <= to + 128 + 30 && c != to + 128 + 23)) U16(t)[i] = c + d;
    }
    return t;
}
Ref N_String_toLowerCase__V(Ref s) { return recase(s, 'A', 0x40, 32); }
Ref N_String_toUpperCase__V(Ref s) { return recase(s, 'a', 0x60, -32); }
Ref N_String_trim__V(Ref s)
{
    int a = 0, b = LEN(s);
    while (a < b && U16(s)[a] <= ' ') a++;
    while (a < b && U16(s)[b - 1] <= ' ') b--;
    return N_String_substring__I_I(s, a, b);
}
Ref N_String_valueOf__AC_I_I(Ref a, int32_t i, int32_t n) { return string_of(U16(a) + i, n); }
Ref N_String_valueOf__AC(Ref a) { return string_of(DATA(a), LEN(a)); }
Ref N_String_valueOf__C(int32_t c) { uint16_t u = c; return string_of(&u, 1); }
static int number(char *out, int64_t v)
{
    char t[24]; int n = 0, k = 0;
    uint64_t u = v < 0 ? -(uint64_t)v : v;
    do t[n++] = '0' + u % 10; while (u /= 10);
    if (v < 0) out[k++] = '-';
    while (n) out[k++] = t[--n];
    out[k] = 0;
    return k;
}
Ref N_String_valueOf__J(int64_t v) { char t[24]; number(t, v); return string_ascii(t); }
Ref N_String_valueOf__I(int32_t v) { return N_String_valueOf__J(v); }
Ref N_Integer_toString__I(int32_t v) { return N_String_valueOf__J(v); }
Ref N_String_valueOf__D(double d)
{
    char t[48]; int n = 0;
    if (d < 0) { t[n++] = '-'; d = -d; }
    int64_t whole = D2J(d);
    n += number(t + n, whole);
    t[n++] = '.';
    double part = d - (double)whole;
    int digits = 0;
    do { part *= 10; int c = D2I(part); t[n++] = '0' + c; part -= c; } while (++digits < 6 && part > 1e-6);
    t[n] = 0;
    return string_ascii(t);
}
Ref N_String_valueOf__F(float f) { return N_String_valueOf__D(f); }
Ref N_String_valueOf__Z(int32_t v) { return string_ascii(v ? "true" : "false"); }
Ref N_String_valueOf__Object(Ref o)
{
    if (!o) return string_ascii("null");
    return is(o, &K_java_lang_String) ? o : string_ascii(((Object *)o)->cls->name);
}

struct X_StringBuilder { Object h; Ref text; int32_t count; };
static const uint16_t refs_sb[] = {offsetof(struct X_StringBuilder, text), 0};
CLASS(java_lang_StringBuilder, "Ljava/lang/StringBuilder;", &K_java_lang_Object, .size = sizeof(struct X_StringBuilder), .refs = refs_sb);
static Ref append(Ref b, Ref s)
{
    struct X_StringBuilder *sb = NN(b);
    if (!s) s = string_ascii("null");
    int n = LEN(s);
    if (!sb->text || sb->count + n > LEN(sb->text)) {
        Ref t = new_array(&K_java_lang_String, 2 * (sb->count + n) + 16);
        if (sb->count) memcpy(DATA(t), DATA(sb->text), 2 * sb->count);
        sb->text = t;
    }
    memcpy(U16(sb->text) + sb->count, DATA(s), 2 * n);
    sb->count += n;
    return b;
}
void N_StringBuilder_new__V(Ref b) { }
void N_StringBuilder_new__String(Ref b, Ref s) { append(b, NN(s)); }
Ref N_StringBuilder_append__String(Ref b, Ref s) { return append(b, s); }
Ref N_StringBuilder_append__Object(Ref b, Ref o) { return append(b, N_String_valueOf__Object(o)); }
Ref N_StringBuilder_append__C(Ref b, int32_t c) { return append(b, N_String_valueOf__C(c)); }
Ref N_StringBuilder_append__D(Ref b, double d) { return append(b, N_String_valueOf__D(d)); }
Ref N_StringBuilder_append__I(Ref b, int32_t i) { return append(b, N_String_valueOf__I(i)); }
Ref N_StringBuilder_append__Z(Ref b, int32_t z) { return append(b, N_String_valueOf__Z(z)); }
Ref N_StringBuilder_toString__V(Ref b) { struct X_StringBuilder *s = b; return s->text ? string_of(DATA(s->text), s->count) : string_ascii(""); }

/* ---- Boxes ---- */

#define BOX(id, java, type, T, sig, value) \
    struct X_##id { Object h; type v; }; \
    CLASS(java_lang_##id, java, &K_java_lang_Object, .size = sizeof(struct X_##id)); \
    void N_##id##_new__##sig(Ref o, T v) { ((struct X_##id *)o)->v = v; } \
    T N_##id##_##value##__V(Ref o) { return ((struct X_##id *)NN(o))->v; }
BOX(Integer, "Ljava/lang/Integer;", int32_t, int32_t, I, intValue)
BOX(Byte, "Ljava/lang/Byte;", int8_t, int32_t, B, byteValue)
BOX(Double, "Ljava/lang/Double;", double, double, D, doubleValue)
BOX(Long, "Ljava/lang/Long;", int64_t, int64_t, J, longValue)
Ref N_Integer_valueOf__I(int32_t v) { Ref o = new_object(&K_java_lang_Integer); N_Integer_new__I(o, v); return o; }
Ref N_Long_valueOf__J(int64_t v) { Ref o = new_object(&K_java_lang_Long); N_Long_new__J(o, v); return o; }

static int equal(Ref a, Ref b)
{
    if (a == b) return 1;
    if (!a || !b || ((Object *)a)->cls != ((Object *)b)->cls) return 0;
    const Class *c = ((Object *)a)->cls;
    if (c == &K_java_lang_Integer) return ((struct X_Integer *)a)->v == ((struct X_Integer *)b)->v;
    if (c == &K_java_lang_Byte) return ((struct X_Byte *)a)->v == ((struct X_Byte *)b)->v;
    if (c == &K_java_lang_String) return same_text(a, b);
    return 0;
}

/* ---- Lists: Vector, ArrayList and Stack are the same here ---- */

struct X_List { Object h; Ref items; int32_t count; };
static const uint16_t refs_list[] = {offsetof(struct X_List, items), 0};
#define LIST(id, java) CLASS(java_util_##id, java, &K_java_lang_Object, .size = sizeof(struct X_List), .refs = refs_list)
LIST(Vector, "Ljava/util/Vector;"); LIST(ArrayList, "Ljava/util/ArrayList;"); LIST(Stack, "Ljava/util/Stack;");
#define L(o) ((struct X_List *)NN(o))
#define ITEM(l) ((Ref *)DATA((l)->items))

static void list_insert(Ref o, Ref x, int32_t i)
{
    struct X_List *l = L(o);
    if (i < 0 || i > l->count) bad_index(i, l->count, __func__, 0);
    if (!l->items || l->count == LEN(l->items)) {
        Ref t = new_array(&K_items, l->count * 2 + 10);
        if (l->count) memcpy(DATA(t), DATA(l->items), sizeof(Ref) * l->count);
        l->items = t;
    }
    memmove(ITEM(l) + i + 1, ITEM(l) + i, sizeof(Ref) * (l->count - i));
    ITEM(l)[i] = x;
    l->count++;
}
static Ref list_get(Ref o, int32_t i)
{
    struct X_List *l = L(o);
    if ((uint32_t)i >= (uint32_t)l->count) bad_index(i, l->count, __func__, 0);
    return ITEM(l)[i];
}
static Ref list_remove(Ref o, int32_t i)
{
    struct X_List *l = L(o);
    Ref x = list_get(o, i);
    l->count--;
    memmove(ITEM(l) + i, ITEM(l) + i + 1, sizeof(Ref) * (l->count - i));
    ITEM(l)[l->count] = 0;
    return x;
}
static void list_clear(Ref o) { L(o)->items = 0; L(o)->count = 0; }
static int32_t list_find(Ref o, Ref x)
{
    for (int i = 0; i < L(o)->count; i++) if (equal(ITEM(L(o))[i], x)) return i;
    return -1;
}
void N_Vector_new__V(Ref o) { }
void N_Vector_addElement__Object(Ref o, Ref x) { list_insert(o, x, L(o)->count); }
void N_Vector_insertElementAt__Object_I(Ref o, Ref x, int32_t i) { list_insert(o, x, i); }
int32_t N_Vector_contains__Object(Ref o, Ref x) { return list_find(o, x) >= 0; }
void N_Vector_copyInto__AObject(Ref o, Ref a) { if (L(o)->count) memcpy(DATA(a), ITEM(L(o)), sizeof(Ref) * L(o)->count); }
Ref N_Vector_elementAt__I(Ref o, int32_t i) { return list_get(o, i); }
Ref N_Vector_get__I(Ref o, int32_t i) { return list_get(o, i); }
Ref N_Vector_lastElement__V(Ref o) { return list_get(o, L(o)->count - 1); }
Ref N_Vector_remove__I(Ref o, int32_t i) { return list_remove(o, i); }
void N_Vector_removeElementAt__I(Ref o, int32_t i) { list_remove(o, i); }
int32_t N_Vector_removeElement__Object(Ref o, Ref x) { int i = list_find(o, x); if (i >= 0) list_remove(o, i); return i >= 0; }
void N_Vector_removeAllElements__V(Ref o) { list_clear(o); }
int32_t N_Vector_size__V(Ref o) { return L(o)->count; }
void N_ArrayList_new__V(Ref o) { }
int32_t N_ArrayList_add__Object(Ref o, Ref x) { list_insert(o, x, L(o)->count); return 1; }
void N_ArrayList_clear__V(Ref o) { list_clear(o); }
Ref N_ArrayList_get__I(Ref o, int32_t i) { return list_get(o, i); }
int32_t N_ArrayList_isEmpty__V(Ref o) { return !L(o)->count; }
Ref N_ArrayList_remove__I(Ref o, int32_t i) { return list_remove(o, i); }
void N_Stack_new__V(Ref o) { }
int32_t N_Stack_empty__V(Ref o) { return !L(o)->count; }
Ref N_Stack_push__Object(Ref o, Ref x) { list_insert(o, x, L(o)->count); return x; }
Ref N_Stack_pop__V(Ref o) { return list_remove(o, L(o)->count - 1); }
void N_Stack_removeAllElements__V(Ref o) { list_clear(o); }

/* ---- HashMap and Hashtable: open addressing; `gone` marks a removed key ---- */

static const uint16_t refs_map[] = {offsetof(struct X_HashMap, keys), offsetof(struct X_HashMap, values), 0};
CLASS(java_util_HashMap, "Ljava/util/HashMap;", &K_java_lang_Object, .size = sizeof(struct X_HashMap), .refs = refs_map);
CLASS(java_util_Hashtable, "Ljava/util/Hashtable;", &K_java_lang_Object, .size = sizeof(struct X_HashMap), .refs = refs_map);
static Object gone = {&K_java_lang_Object, 0};
#define H(o) ((struct X_HashMap *)NN(o))

static uint32_t hash(Ref k)
{
    uint32_t h = 0;
    if (!k) return 0;
    const Class *c = ((Object *)k)->cls;
    if (c == &K_java_lang_Integer) h = ((struct X_Integer *)k)->v;
    else if (c == &K_java_lang_Byte) h = ((struct X_Byte *)k)->v;
    else if (c == &K_java_lang_String) for (int i = 0; i < LEN(k); i++) h = h * 31 + U16(k)[i];
    else h = (uint32_t)(uintptr_t)k >> 4;
    return h * 0x9E3779B1u ^ h >> 15;
}
/* Place of the key, or -1. `count` includes the removed ones. */
static int32_t map_find(struct X_HashMap *m, Ref k)
{
    if (!m->keys) return -1;
    uint32_t n = LEN(m->keys);
    for (uint32_t i = hash(k) & (n - 1);; i = (i + 1) & (n - 1)) {
        Ref x = ((Ref *)DATA(m->keys))[i];
        if (!x) return -1;
        if (x != &gone && equal(x, k)) return i;
    }
}
static void map_put(struct X_HashMap *m, Ref k, Ref v)
{
    int32_t i = map_find(m, k);
    if (i < 0) {
        if (!m->keys || m->count * 4 >= LEN(m->keys) * 3) {
            Ref ks = m->keys, vs = m->values;
            int live = 0, size = 16;
            for (int j = 0; ks && j < LEN(ks); j++) { Ref x = ((Ref *)DATA(ks))[j]; live += x && x != &gone; }
            while (size < live * 2 + 2) size *= 2;
            Ref nk = new_array(&K_items, size), nv = new_array(&K_items, size);
            m->keys = nk; m->values = nv; m->count = 0;
            for (int j = 0; ks && j < LEN(ks); j++) { Ref x = ((Ref *)DATA(ks))[j]; if (x && x != &gone) map_put(m, x, ((Ref *)DATA(vs))[j]); }
        }
        uint32_t n = LEN(m->keys), h = hash(k) & (n - 1);
        while (((Ref *)DATA(m->keys))[h]) h = (h + 1) & (n - 1);
        i = h;
        ((Ref *)DATA(m->keys))[i] = k;
        m->count++;
    }
    ((Ref *)DATA(m->values))[i] = v;
}
static Ref map_get(Ref o, Ref k) { int32_t i = map_find(H(o), k); return i < 0 ? 0 : ((Ref *)DATA(H(o)->values))[i]; }
void N_HashMap_new__V(Ref o) { }
void N_Hashtable_new__V(Ref o) { }
void N_HashMap_clear__V(Ref o) { H(o)->keys = H(o)->values = 0; H(o)->count = 0; }
int32_t N_HashMap_containsKey__Object(Ref o, Ref k) { return map_find(H(o), k) >= 0; }
Ref N_HashMap_get__Object(Ref o, Ref k) { return map_get(o, k); }
Ref N_Hashtable_get__Object(Ref o, Ref k) { return map_get(o, k); }
Ref N_HashMap_put__Object_Object(Ref o, Ref k, Ref v) { Ref old = map_get(o, k); map_put(H(o), k, v); return old; }
Ref N_Hashtable_put__Object_Object(Ref o, Ref k, Ref v) { return N_HashMap_put__Object_Object(o, k, v); }
Ref N_HashMap_remove__Object(Ref o, Ref k)
{
    int32_t i = map_find(H(o), k);
    if (i < 0) return 0;
    Ref v = ((Ref *)DATA(H(o)->values))[i];
    ((Ref *)DATA(H(o)->keys))[i] = &gone;
    ((Ref *)DATA(H(o)->values))[i] = 0;
    return v;
}
/* The collection of values and its iterator are one object */
struct X_Iterator { Object h; Ref map; int32_t next, last; };
static const uint16_t refs_iterator[] = {offsetof(struct X_Iterator, map), 0};
static const Class K_iterator = {.name = "iterator", .super = &K_java_lang_Object, .size = sizeof(struct X_Iterator), .refs = refs_iterator};
#define I(o) ((struct X_Iterator *)NN(o))
Ref N_HashMap_values__V(Ref o) { Ref i = new_object(&K_iterator); I(i)->map = o; return i; }
Ref N_Collection_iterator__V(Ref c) { return N_HashMap_values__V(I(c)->map); }
int32_t N_Iterator_hasNext__V(Ref o)
{
    struct X_Iterator *i = I(o); struct X_HashMap *m = i->map;
    while (m->keys && i->next < LEN(m->keys)) {
        Ref k = ((Ref *)DATA(m->keys))[i->next];
        if (k && k != &gone) return 1;
        i->next++;
    }
    return 0;
}
Ref N_Iterator_next__V(Ref o)
{
    if (!N_Iterator_hasNext__V(o)) throw_new(&K_java_lang_RuntimeException, "NoSuchElement");
    I(o)->last = I(o)->next++;
    return ((Ref *)DATA(((struct X_HashMap *)I(o)->map)->values))[I(o)->last];
}
void N_Iterator_remove__V(Ref o)
{
    struct X_HashMap *m = I(o)->map;
    ((Ref *)DATA(m->keys))[I(o)->last] = &gone;
    ((Ref *)DATA(m->values))[I(o)->last] = 0;
}

/* ---- Random, as in Java ---- */

struct X_Random { Object h; int64_t seed; };
CLASS(java_util_Random, "Ljava/util/Random;", &K_java_lang_Object, .size = sizeof(struct X_Random));
void N_Random_setSeed__J(Ref o, int64_t s) { ((struct X_Random *)o)->seed = (s ^ 0x5DEECE66DLL) & ((1LL << 48) - 1); }
void N_Random_new__V(Ref o) { static int64_t n; N_Random_setSeed__J(o, plat_ms() * 1000003LL + n++ * 7919); }
static int32_t bits(Ref o, int n)
{
    struct X_Random *r = NN(o);
    r->seed = ((uint64_t)r->seed * 0x5DEECE66DULL + 0xB) & ((1ULL << 48) - 1);
    return (int32_t)(r->seed >> (48 - n));
}
int32_t N_Random_nextInt__I(Ref o, int32_t n)
{
    if (n <= 0) throw_new(&K_java_lang_IllegalArgumentException, "n must be positive");
    if (!(n & (n - 1))) return (int32_t)(((int64_t)n * bits(o, 31)) >> 31);
    int32_t b, v;
    do { b = bits(o, 31); v = b % n; } while ((int32_t)((uint32_t)b - v + (n - 1)) < 0);
    return v;
}
float N_Random_nextFloat__V(Ref o) { return bits(o, 24) / (float)(1 << 24); }
double N_Random_nextDouble__V(Ref o) { int64_t a = (int64_t)bits(o, 26) << 27; return (double)(a + bits(o, 27)) * 1.1102230246251565e-16; }

/* ---- System ---- */

void N_Object_new__V(Ref o) { }
int64_t N_System_currentTimeMillis__V(void) { return plat_ms() + 1000000; }
void N_System_gc__V(void) { collect(); }
void N_System_arraycopy__Object_I_Object_I_I(Ref a, int32_t i, Ref b, int32_t j, int32_t n)
{
    int size = ((Object *)NN(a))->cls->item_size;
    if (i < 0 || j < 0 || n < 0 || i + n > LEN(a) || j + n > LEN(b)) bad_index(i + n, LEN(a), __func__, j + n);
    memmove((char *)DATA(b) + j * size, (char *)DATA(a) + i * size, n * size);
}
extern const Class K_AZ __attribute__((weak)), K_AB __attribute__((weak)), K_AI __attribute__((weak));
Ref N_Array_newInstance__Class_AI(Ref cls, Ref sizes)
{
    /* Arrays of arrays: `cls` is the kind of the innermost items */
    static Class levels[32]; static int used;
    const Class *item = (const Class *)cls; int n = LEN(sizes);
    const Class *kinds[4]; kinds[n] = item;
    for (int k = n - 1; k >= 0; k--) {
        const Class *in = kinds[k + 1]; int i;
        for (i = 0; i < used && levels[i].item != in; i++);
        if (i == used) {
            int prim = in->kind == K_PRIMITIVE;
            char t = in->name[0];
            levels[used++] = (Class){.name = "[", .super = &K_java_lang_Object, .kind = prim ? K_DATA : K_REFS,
                .item_size = !prim ? sizeof(Ref) : t == 'J' || t == 'D' ? 8 : t == 'I' || t == 'F' ? 4 : t == 'C' || t == 'S' ? 2 : 1, .item = in};
        }
        kinds[k] = &levels[i];
    }
    int32_t *len = DATA(sizes);
    Ref a = new_array(kinds[0], len[0]);
    if (n >= 2) for (int i = 0; i < len[0]; i++) {
        Ref b = new_array(kinds[1], len[1]);
        ((Ref *)DATA(a))[i] = b;
        if (n >= 3) for (int j = 0; j < len[1]; j++) { Ref c = new_array(kinds[2], len[2]); ((Ref *)DATA(b))[j] = c; }
    }
    return a;
}
static const Class K_boolean = {.name = "Z", .kind = K_PRIMITIVE}, K_byte = {.name = "B", .kind = K_PRIMITIVE};
Ref ES_Boolean_TYPE = (Ref)&K_boolean, ES_Byte_TYPE = (Ref)&K_byte;
