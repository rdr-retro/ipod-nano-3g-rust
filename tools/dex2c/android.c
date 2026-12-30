/* The part of Android that the translated code uses: pictures, text, sound,
 * resources and preferences. Pictures are RGB565 with 8 bits of transparency apart. */
#include "game.h"
#include "plat.h"
#include "mixer.h"

#define OBJ &K_java_lang_Object
#define DEFINE(id, java, type, r) const Class K_android_##id = {.name = java, .super = OBJ, .size = sizeof(type), .refs = r}
#define MIN(a, b) ((a) < (b) ? (a) : (b))
#define MAX(a, b) ((a) > (b) ? (a) : (b))

static Object enums[16] = {[0 ... 15] = {&K_java_lang_Object}};
Ref ES_Bitmap_Config_ARGB_4444 = &enums[0], ES_Bitmap_Config_ARGB_8888 = &enums[1], ES_Bitmap_Config_RGB_565 = &enums[2];
Ref ES_Paint_Align_CENTER = &enums[3], ES_Paint_Align_LEFT = &enums[4], ES_Paint_Align_RIGHT = &enums[5], ES_Paint_Style_FILL = &enums[6];
Ref ES_Path_FillType_EVEN_ODD = &enums[7], ES_PorterDuff_Mode_SRC_IN = &enums[8], ES_Shader_TileMode_CLAMP = &enums[9], ES_Typeface_DEFAULT = &enums[10];

/* ---- The pack ---- */

#define U32(p) (*(const uint32_t *)(p))
static const uint8_t *row(int section, int size, int i) { return plat_pack + U32(plat_pack + 4 + 8 * section) + size * i; }
static int rows(int section) { return U32(plat_pack + 8 + 8 * section); }
enum { ARRAYS, PICTURES, TEXTS, LETTERS, SOUNDS };
static const uint8_t *find(int section, int size, uint32_t id)
{
    int a = 0, b = rows(section);
    while (a < b) {
        int m = (a + b) / 2; uint32_t x = U32(row(section, size, m));
        if (x == id) return row(section, size, m);
        if (x < id) a = m + 1; else b = m;
    }
    return 0;
}

/* ---- Pictures ---- */

struct Bitmap { Object h; int32_t w, height; uint16_t *px; uint8_t *alpha; Ref config; int8_t mine; };
static void bitmap_free(Ref o)
{
    struct Bitmap *b = o;
    if (b->mine) { big_free(b->px); if (b->alpha) big_free(b->alpha); }
    b->px = 0; b->alpha = 0; b->mine = 0;
}
static const Class K_bitmap = {.name = "Bitmap", .super = OBJ, .size = sizeof(struct Bitmap), .finalize = bitmap_free};
#define B(o) ((struct Bitmap *)NN(o))

static struct Bitmap *bitmap(int w, int h, int alpha)
{
    struct Bitmap *b = new_object(&K_bitmap);
    b->w = w; b->height = h; b->mine = 1;
    b->px = big_alloc(2 * w * h);
    if (!b->px) { collect(); b->px = big_alloc(2 * w * h); }
    if (alpha) { b->alpha = big_alloc(w * h); if (!b->alpha) { collect(); b->alpha = big_alloc(w * h); } }
    if (!b->px || (alpha && !b->alpha)) plat_fatal("out of memory for pictures", "", w * h);
    memset(b->px, 0, 2 * w * h);
    if (alpha) memset(b->alpha, 0, w * h);
    b->config = alpha ? ES_Bitmap_Config_ARGB_8888 : ES_Bitmap_Config_RGB_565;
    return b;
}
Ref N_Bitmap_createBitmap__I_I_Bitmap_Config(int32_t w, int32_t h, Ref config) { return bitmap(w, h, config != ES_Bitmap_Config_RGB_565); }
Ref N_Bitmap_getConfig__V(Ref b) { return B(b)->config; }
int32_t N_Bitmap_getWidth__V(Ref b) { return B(b)->w; }
int32_t N_Bitmap_getHeight__V(Ref b) { return B(b)->height; }
int32_t N_Bitmap_getRowBytes__V(Ref b) { return 2 * B(b)->w; }
int32_t N_Bitmap_hasAlpha__V(Ref b) { return B(b)->alpha != 0; }
int32_t N_Bitmap_isMutable__V(Ref b) { return B(b)->mine; }
void N_Bitmap_recycle__V(Ref b) { bitmap_free(NN(b)); }
static inline uint16_t rgb(uint32_t c) { return (c >> 8 & 0xF800) | (c >> 5 & 0x07E0) | (c >> 3 & 0x1F); }
void N_Bitmap_eraseColor__I(Ref o, int32_t color)
{
    struct Bitmap *b = B(o); uint16_t c = rgb(color); int n = b->w * b->height;
    for (int i = 0; i < n; i++) b->px[i] = c;
    if (b->alpha) memset(b->alpha, (uint32_t)color >> 24, n);
}

/* Where the point (x, y) of a turned picture comes from: start and steps */
typedef struct { int start, dx, dy, w, h; } Turn;
static Turn turned(const struct Bitmap *s, int xx, int xy, int yx, int yy)
{
    /* The matrix is of -1, 0 and 1: its inverse is its transpose */
    Turn t; int across = xx != 0;
    t.w = across ? s->w : s->height; t.h = across ? s->height : s->w;
    int sx0 = 0, sy0 = 0;
    if (xx < 0) sx0 = s->w - 1;
    if (yx < 0) sx0 = s->w - 1;
    if (yy < 0) sy0 = s->height - 1;
    if (xy < 0) sy0 = s->height - 1;
    t.start = sy0 * s->w + sx0;
    t.dx = xx + xy * s->w; /* one step right */
    t.dy = yx + yy * s->w; /* one step down */
    return t;
}

struct Canvas { Object h; Ref bitmap; int32_t n; int16_t clip[24][4]; };
static const uint16_t refs_canvas[] = {offsetof(struct Canvas, bitmap), 0};
DEFINE(graphics_Canvas, "Landroid/graphics/Canvas;", struct Canvas, refs_canvas);
#define C(o) ((struct Canvas *)NN(o))

void N_Canvas_new__Bitmap(Ref o, Ref b)
{
    struct Canvas *c = o; c->bitmap = NN(b); c->n = 0;
    c->clip[0][0] = c->clip[0][1] = 0; c->clip[0][2] = B(b)->w; c->clip[0][3] = B(b)->height;
}
int32_t N_Canvas_getWidth__V(Ref o) { return B(C(o)->bitmap)->w; }
int32_t N_Canvas_getHeight__V(Ref o) { return B(C(o)->bitmap)->height; }
int32_t N_Canvas_getSaveCount__V(Ref o) { return C(o)->n + 1; }
int32_t N_Canvas_save__V(Ref o)
{
    struct Canvas *c = C(o);
    if (c->n == 23) plat_fatal("too many clips", "", 0);
    memcpy(c->clip[c->n + 1], c->clip[c->n], 8); return ++c->n;
}
void N_Canvas_restore__V(Ref o) { if (C(o)->n) C(o)->n--; }
int32_t N_Canvas_clipRect__I_I_I_I(Ref o, int32_t x1, int32_t y1, int32_t x2, int32_t y2)
{
    int16_t *k = C(o)->clip[C(o)->n];
    k[0] = MAX(k[0], MIN(x1, 9999)); k[1] = MAX(k[1], MIN(y1, 9999)); k[2] = MIN(k[2], MAX(x2, 0)); k[3] = MIN(k[3], MAX(y2, 0));
    if (k[2] < k[0]) k[2] = k[0];
    if (k[3] < k[1]) k[3] = k[1];
    return k[0] < k[2] && k[1] < k[3];
}
int32_t N_Canvas_getClipBounds__Rect(Ref o, Ref r)
{
    int16_t *k = C(o)->clip[C(o)->n]; struct X_Rect *x = NN(r);
    x->left = k[0]; x->top = k[1]; x->right = k[2]; x->bottom = k[3];
    return k[0] < k[2] && k[1] < k[3];
}

static inline uint16_t mix(uint16_t below, uint16_t above, uint32_t a)
{
    /* 5 bits of transparency, the three colours at once */
    a = (a + 4) >> 3;
    uint32_t x = (below | below << 16) & 0x07E0F81F, y = (above | above << 16) & 0x07E0F81F;
    x = (x + ((y - x) * a >> 5)) & 0x07E0F81F;
    return x | x >> 16;
}

static void draw(struct Canvas *c, const struct Bitmap *s, int x, int y, Turn t)
{
    struct Bitmap *d = B(c->bitmap); int16_t *k = c->clip[c->n];
    int x1 = MAX(x, k[0]), x2 = MIN(x + t.w, k[2]), y1 = MAX(y, k[1]), y2 = MIN(y + t.h, k[3]);
    if (x1 >= x2 || y1 >= y2 || !s->px || !d->px) return;
    int n = x2 - x1;
    for (int j = y1; j < y2; j++) {
        int from = t.start + (j - y) * t.dy + (x1 - x) * t.dx, step = t.dx;
        uint16_t *to = d->px + j * d->w + x1; uint8_t *ta = d->alpha ? d->alpha + j * d->w + x1 : 0;
        const uint16_t *p = s->px + from;
        if (!s->alpha) {
            if (step == 1) memcpy(to, p, 2 * n);
            else for (int i = 0; i < n; i++, p += step) to[i] = *p;
            if (ta) memset(ta, 255, n);
            continue;
        }
        const uint8_t *a = s->alpha + from;
        if (!ta) for (int i = 0; i < n; i++, p += step, a += step) {
            uint32_t q = *a;
            if (q >= 252) to[i] = *p;
            else if (q >= 4) to[i] = mix(to[i], *p, q);
        } else for (int i = 0; i < n; i++, p += step, a += step) {
            uint32_t q = *a, under = ta[i];
            if (!q) continue;
            if (q >= 252 || !under) { to[i] = *p; ta[i] = q; continue; }
            uint32_t sum = q + under * (255 - q) / 255;
            to[i] = mix(to[i], *p, q * 255 / sum); ta[i] = sum;
        }
    }
}
void N_Canvas_drawBitmap__Bitmap_F_F_Paint(Ref o, Ref b, float x, float y, Ref paint)
{
    draw(C(o), B(b), F2I(x), F2I(y), (Turn){0, 1, B(b)->w, B(b)->w, B(b)->height});
}

struct Matrix { Object h; float xx, xy, yx, yy, x, y; }; /* x' = xx x + xy y + x */
DEFINE(graphics_Matrix, "Landroid/graphics/Matrix;", struct Matrix, 0);
#define M(o) ((struct Matrix *)NN(o))
static void matrix(Ref o, float xx, float xy, float yx, float yy) { struct Matrix *m = M(o); m->xx = xx; m->xy = xy; m->yx = yx; m->yy = yy; m->x = m->y = 0; }
void N_Matrix_new__V(Ref o) { matrix(o, 1, 0, 0, 1); }
void N_Matrix_setScale__F_F(Ref o, float x, float y) { matrix(o, x, 0, 0, y); }
static void quarter(int degrees, int *cos, int *sin) { static const int8_t s[] = {0, 1, 0, -1}; int q = degrees / 90 & 3; *sin = s[q]; *cos = s[(q + 1) & 3]; }
void N_Matrix_setRotate__F(Ref o, float a) { int c, s; quarter(F2I(a), &c, &s); matrix(o, c, -s, s, c); }
int32_t N_Matrix_postRotate__F(Ref o, float a)
{
    int c, s; quarter(F2I(a), &c, &s); struct Matrix m = *M(o), *r = o;
    r->xx = c * m.xx - s * m.yx; r->xy = c * m.xy - s * m.yy; r->yx = s * m.xx + c * m.yx; r->yy = s * m.xy + c * m.yy;
    r->x = c * m.x - s * m.y; r->y = s * m.x + c * m.y;
    return 1;
}
int32_t N_Matrix_postTranslate__F_F(Ref o, float x, float y) { M(o)->x += x; M(o)->y += y; return 1; }
void N_Matrix_set__Matrix(Ref o, Ref from) { struct Matrix *a = M(o), *b = M(from); memcpy(&a->xx, &b->xx, 6 * sizeof(float)); }
static Turn turn_of(const struct Bitmap *b, struct Matrix *m, int *x, int *y)
{
    int xx = F2I(m->xx), xy = F2I(m->xy), yx = F2I(m->yx), yy = F2I(m->yy);
    /* Corner of the result: the origin moves when a side is turned */
    *x = F2I(m->x) - (xx < 0 ? b->w : 0) - (xy < 0 ? b->height : 0);
    *y = F2I(m->y) - (yx < 0 ? b->w : 0) - (yy < 0 ? b->height : 0);
    /* To go right in the result is to move by the first row in the source */
    Turn t; int across = xx != 0;
    t.w = across ? b->w : b->height; t.h = across ? b->height : b->w;
    t.dx = xx + xy * b->w; t.dy = yx + yy * b->w;
    t.start = (xx < 0 || yx < 0 ? b->w - 1 : 0) + (yy < 0 || xy < 0 ? b->height - 1 : 0) * b->w;
    return t;
}
void N_Canvas_drawBitmap__Bitmap_Matrix_Paint(Ref o, Ref b, Ref m, Ref paint)
{
    int x, y; Turn t = turn_of(B(b), M(m), &x, &y);
    draw(C(o), B(b), x, y, t);
}
Ref N_Bitmap_createBitmap__Bitmap_I_I_I_I_Matrix_Z(Ref b, int32_t x, int32_t y, int32_t w, int32_t h, Ref m, int32_t filter)
{
    Turn t = turn_of(B(b), M(m), &x, &y); struct Bitmap *r = bitmap(t.w, t.h, B(b)->alpha != 0);
    for (int j = 0; j < t.h; j++) for (int i = 0; i < t.w; i++) {
        int from = t.start + j * t.dy + i * t.dx;
        r->px[j * t.w + i] = B(b)->px[from];
        if (r->alpha) r->alpha[j * t.w + i] = B(b)->alpha[from];
    }
    return r;
}

/* ---- Lines, areas and text ---- */

struct Paint { Object h; int32_t color; Ref align; float size; int8_t italic; };
DEFINE(graphics_Paint, "Landroid/graphics/Paint;", struct Paint, 0);
#define P(o) ((struct Paint *)NN(o))
void N_Paint_new__V(Ref o) { P(o)->color = 0xFF000000; P(o)->align = ES_Paint_Align_LEFT; P(o)->size = 12; }
void N_Paint_new__Paint(Ref o, Ref p) { P(o)->color = P(p)->color; P(o)->align = P(p)->align; P(o)->size = P(p)->size; P(o)->italic = P(p)->italic; }
void N_Paint_setColor__I(Ref o, int32_t c) { P(o)->color = c; }
void N_Paint_setTextAlign__Paint_Align(Ref o, Ref a) { P(o)->align = a; }
void N_Paint_setTextSize__F(Ref o, float s) { P(o)->size = s; }
float N_Paint_getTextSize__V(Ref o) { return P(o)->size; }
void N_Paint_setAntiAlias__Z(Ref o, int32_t v) { }
void N_Paint_setSubpixelText__Z(Ref o, int32_t v) { }
void N_Paint_setStyle__Paint_Style(Ref o, Ref s) { }
struct Typeface { Object h; int32_t italic; };
static const Class K_typeface = {.name = "Typeface", .super = OBJ, .size = sizeof(struct Typeface)};
Ref N_Typeface_create__Typeface_I(Ref family, int32_t style) { struct Typeface *t = new_object(&K_typeface); t->italic = style >> 1 & 1; return t; }
Ref N_Paint_setTypeface__Typeface(Ref o, Ref t) { P(o)->italic = ((struct Typeface *)NN(t))->italic; return t; }

static void span(struct Canvas *c, int x1, int x2, int y, uint32_t color)
{
    struct Bitmap *d = B(c->bitmap); int16_t *k = c->clip[c->n]; uint32_t a = color >> 24; uint16_t p = rgb(color);
    x1 = MAX(x1, k[0]); x2 = MIN(x2, k[2]);
    if (y < k[1] || y >= k[3] || !a) return;
    uint16_t *to = d->px + y * d->w;
    if (a >= 252) for (int x = x1; x < x2; x++) to[x] = p;
    else for (int x = x1; x < x2; x++) to[x] = mix(to[x], p, a);
    if (d->alpha) for (int x = x1; x < x2; x++) d->alpha[y * d->w + x] = MAX(d->alpha[y * d->w + x], a);
}
void N_Canvas_drawRect__F_F_F_F_Paint(Ref o, float x1, float y1, float x2, float y2, Ref p)
{
    int16_t *k = C(o)->clip[C(o)->n]; int a = MAX(F2I(y1), k[1]), b = MIN(F2I(y2), k[3]);
    for (int y = a; y < b; y++) span(C(o), F2I(x1), F2I(x2), y, P(p)->color);
}
void N_Canvas_drawPoint__F_F_Paint(Ref o, float x, float y, Ref p) { span(C(o), F2I(x), F2I(x) + 1, F2I(y), P(p)->color); }
void N_Canvas_drawPoints__AF_I_I_Paint(Ref o, Ref points, int32_t from, int32_t n, Ref p)
{
    float *f = DATA(NN(points)); n = MIN(n, LEN(points) - from);
    for (int i = from; i + 1 < from + n; i += 2) span(C(o), F2I(f[i]), F2I(f[i]) + 1, F2I(f[i + 1]), P(p)->color);
}
void N_Canvas_drawLine__F_F_F_F_Paint(Ref o, float fx1, float fy1, float fx2, float fy2, Ref p)
{
    int x = F2I(fx1), y = F2I(fy1), x2 = F2I(fx2), y2 = F2I(fy2);
    int dx = N_Math_abs__I(x2 - x), dy = -N_Math_abs__I(y2 - y), sx = x < x2 ? 1 : -1, sy = y < y2 ? 1 : -1, e = dx + dy;
    for (int i = 0; i < 4000; i++) {
        span(C(o), x, x + 1, y, P(p)->color);
        if (x == x2 && y == y2) break;
        int t = 2 * e;
        if (t >= dy) { e += dy; x += sx; }
        if (t <= dx) { e += dx; y += sy; }
    }
}
struct Path { Object h; int32_t n; float p[8][2]; };
DEFINE(graphics_Path, "Landroid/graphics/Path;", struct Path, 0);
void N_Path_new__V(Ref o) { }
void N_Path_setFillType__Path_FillType(Ref o, Ref t) { }
void N_Path_reset__V(Ref o) { ((struct Path *)o)->n = 0; }
void N_Path_moveTo__F_F(Ref o, float x, float y) { struct Path *p = NN(o); if (p->n < 8) { p->p[p->n][0] = x; p->p[p->n++][1] = y; } }
void N_Path_lineTo__F_F(Ref o, float x, float y) { N_Path_moveTo__F_F(o, x, y); }
void N_Canvas_drawPath__Path_Paint(Ref o, Ref path, Ref paint)
{
    struct Path *p = NN(path); int16_t *k = C(o)->clip[C(o)->n];
    if (p->n < 3) return;
    float top = p->p[0][1], bottom = top;
    for (int i = 1; i < p->n; i++) { top = MIN(top, p->p[i][1]); bottom = MAX(bottom, p->p[i][1]); }
    for (int y = MAX(F2I(top), k[1]); y <= F2I(bottom) && y < k[3]; y++) {
        float at[8], line = y + .5f; int n = 0;
        for (int i = 0; i < p->n; i++) {
            float *a = p->p[i], *b = p->p[(i + 1) % p->n];
            if ((a[1] <= line) != (b[1] <= line)) at[n++] = a[0] + (line - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
        }
        for (int i = 1; i < n; i++) for (int j = i; j && at[j] < at[j - 1]; j--) { float t = at[j]; at[j] = at[j - 1]; at[j - 1] = t; }
        for (int i = 0; i + 1 < n; i += 2) span(C(o), F2I(at[i] + .5f), F2I(at[i + 1] + .5f), y, P(paint)->color);
    }
}

typedef struct { uint8_t size, italic; uint16_t count; uint32_t chars, glyphs; } Letters;
typedef struct { uint32_t bits; int16_t advance; int8_t x, y; uint8_t w, h, pad[2]; } Glyph;
static const Letters *letters(struct Paint *p)
{
    const Letters *best = 0; int size = F2I(p->size + .5f), far = 999;
    for (int i = 0; i < rows(LETTERS); i++) {
        const Letters *l = (const Letters *)row(LETTERS, 12, i); int d = N_Math_abs__I(l->size - size);
        if (l->italic == p->italic && d < far) { best = l; far = d; }
    }
    return best;
}
static const Glyph *glyph(const Letters *l, int c)
{
    const uint16_t *chars = (const uint16_t *)(plat_pack + l->chars); int a = 0, b = l->count;
    while (a < b) { int m = (a + b) / 2; if (chars[m] == c) return (const Glyph *)(plat_pack + l->glyphs) + m; if (chars[m] < c) a = m + 1; else b = m; }
    return c == '?' ? 0 : glyph(l, c == '\n' || c == '\t' ? ' ' : '?');
}
static int text_width(const Letters *l, const uint16_t *t, int n) { int w = 0; for (int i = 0; i < n; i++) w += glyph(l, t[i])->advance; return w; }
/* Roboto's measures */
float N_Paint_getFontMetrics__Paint_FontMetrics(Ref o, Ref m)
{
    struct X_Paint_FontMetrics *f = NN(m); float s = P(o)->size;
    f->top = -1.0562f * s; f->ascent = -.9277f * s; f->descent = .2441f * s; f->bottom = .2710f * s; f->leading = 0;
    return f->descent - f->ascent;
}
void N_Paint_FontMetrics_new__V(Ref o) { }
void N_Paint_getTextBounds__String_I_I_Rect(Ref o, Ref s, int32_t a, int32_t b, Ref r)
{
    struct X_Rect *x = NN(r); const Letters *l = letters(P(o));
    x->left = 0; x->right = (text_width(l, (uint16_t *)DATA(NN(s)) + a, b - a) + 63) >> 6; x->top = -l->size * 3 / 4; x->bottom = l->size / 4;
}
void N_Canvas_drawText__String_F_F_Paint(Ref o, Ref s, float fx, float fy, Ref paint)
{
    struct Canvas *c = C(o); struct Paint *p = P(paint); struct Bitmap *d = B(c->bitmap); int16_t *k = c->clip[c->n];
    const Letters *l = letters(p); const uint16_t *t = DATA(NN(s)); int n = LEN(s), x = F2I(fx) * 64, y = F2I(fy);
    uint16_t color = rgb(p->color); uint32_t strong = (uint32_t)p->color >> 24;
    if (p->align == ES_Paint_Align_CENTER) x -= text_width(l, t, n) / 2;
    else if (p->align == ES_Paint_Align_RIGHT) x -= text_width(l, t, n);
    for (int i = 0; i < n; i++) {
        const Glyph *g = glyph(l, t[i]); int gx = ((x + 32) >> 6) + g->x, gy = y + g->y; const uint8_t *bits = plat_pack + g->bits;
        for (int v = MAX(0, k[1] - gy); v < g->h && gy + v < k[3]; v++) for (int u = MAX(0, k[0] - gx); u < g->w && gx + u < k[2]; u++) {
            uint32_t a = bits[v * g->w + u]; int at = (gy + v) * d->w + gx + u;
            if (strong < 255) a = a * strong / 255;
            if (a < 4) continue;
            d->px[at] = a >= 252 ? color : mix(d->px[at], color, a);
            if (d->alpha) d->alpha[at] = MAX(d->alpha[at], a);
        }
        x += g->advance;
    }
}
void N_Rect_new__V(Ref o) { }
void N_Rect_new__I_I_I_I(Ref o, int32_t a, int32_t b, int32_t c, int32_t d) { struct X_Rect *r = o; r->left = a; r->top = b; r->right = c; r->bottom = d; }
int32_t N_Rect_width__V(Ref o) { struct X_Rect *r = NN(o); return r->right - r->left; }

/* ---- The app's own methods for pictures, made again: they come ready in the pack ---- */

static struct Bitmap *filtered(const struct Bitmap *s, Ref filter)
{
    struct Bitmap *r = bitmap(s->w, s->height, s->alpha != 0); int n = s->w * s->height, last = -1; uint16_t result = 0;
    for (int i = 0; i < n; i++) {
        uint16_t c = s->px[i];
        if (s->alpha && !(r->alpha[i] = s->alpha[i])) continue;
        if (c != last) {
            int red = c >> 11, green = c >> 5 & 63, blue = c & 31;
            result = rgb(M_colorFilter_getFilteredINT_888Color(filter, red << 3 | red >> 2, green << 2 | green >> 4, blue << 3 | blue >> 2));
            last = c;
        }
        r->px[i] = result;
    }
    return r;
}
Ref M_colorFilter_getFilteredBitmap(Ref filter, Ref b, int32_t change) { struct Bitmap *r = filtered(B(b), filter); bitmap_free(b); return r; }
int32_t M_GraphicsSupport_loadImage__I_I_colorFilter_Z(Ref gs, int32_t place, int32_t id, Ref filter, int32_t alpha)
{
    struct C_MyImage *image = M_GraphicsSupport_getOrCreateImage(gs, place);
    sound_work(); /* loading a level takes a while */
    if (image->f_bitmap && B(image->f_bitmap)->px && !filter) return 1;
    if (!image->f_loaded) M_MyImage_setInfo(image, id, NN(gs));
    int real = M_GraphicsSupport_resolveResourceId(gs, id, image);
    const uint8_t *r = find(PICTURES, 16, real);
    if (!r) { plat_log("no picture", "", real); return 0; }
    struct Bitmap *b = new_object(&K_bitmap);
    b->w = ((uint16_t *)r)[2]; b->height = ((uint16_t *)r)[3]; b->config = ES_Bitmap_Config_RGB_565;
    b->px = (uint16_t *)(plat_pack + U32(r + 8)); b->alpha = U32(r + 12) ? (uint8_t *)plat_pack + U32(r + 12) : 0;
    if (filter) b = filtered(b, filter);
    M_MyImage_setBitmap(image, b);
    return 1;
}

/* ---- Resources ---- */

static char language[4] = "es";
struct Locale { Object h; Ref name; };
static const uint16_t refs_locale[] = {offsetof(struct Locale, name), 0};
const Class K_java_util_Locale = {.name = "Ljava/util/Locale;", .super = OBJ, .size = sizeof(struct Locale), .refs = refs_locale};
void N_Locale_new__String(Ref o, Ref s) { ((struct Locale *)o)->name = NN(s); }
Ref N_Locale_getLanguage__V(Ref o) { return ((struct Locale *)NN(o))->name; }
Ref N_Locale_getDefault__V(void) { struct Locale *l = new_object(&K_java_util_Locale); l->name = string_ascii(language); return l; }
static const uint16_t refs_config[] = {offsetof(struct X_Configuration, locale), 0};
const Class K_android_content_res_Configuration = {.name = "Configuration", .super = OBJ, .size = sizeof(struct X_Configuration), .refs = refs_config};
void N_Configuration_new__V(Ref o) { }
static Object the_resources = {OBJ};
Ref N_Activity_getResources__V(Ref o) { return &the_resources; }
Ref N_Context_getResources__V(Ref o) { return &the_resources; }
Ref N_Resources_getDisplayMetrics__V(Ref o) { return &the_resources; }
Ref N_Resources_getConfiguration__V(Ref o) { struct X_Configuration *c = new_object(&K_android_content_res_Configuration); c->locale = N_Locale_getDefault__V(); return c; }
void N_Resources_updateConfiguration__Configuration_DisplayMetrics(Ref o, Ref c, Ref m)
{
    Ref l = ((struct X_Configuration *)NN(c))->locale; Ref n = l ? ((struct Locale *)l)->name : 0;
    if (n && LEN(n) >= 2) { language[0] = ((uint16_t *)DATA(n))[0]; language[1] = ((uint16_t *)DATA(n))[1]; }
}
/* The app can change a text */
__attribute__((weak)) const char *other_text(int id) { return 0; }
Ref N_Resources_getString__I(Ref o, int32_t id)
{
    if (other_text(id)) return string_ascii(other_text(id));
    for (int pass = 0; pass < 2; pass++) for (int i = 0; i < rows(TEXTS); i++) {
        const uint8_t *r = row(TEXTS, 12, i);
        if (U32(r + 4) == (uint32_t)id && r[0] == (pass ? 'e' : language[0]) && r[1] == (pass ? 'n' : language[1])) {
            const uint16_t *t = (const uint16_t *)(plat_pack + U32(r + 8)); return string_of(t + 1, t[0]);
        }
    }
    plat_log("no text", "", id);
    return string_ascii("?");
}
Ref N_Resources_getText__I(Ref o, int32_t id) { return N_Resources_getString__I(o, id); }
struct Typed { Object h; const int32_t *v; int32_t n; };
static const Class K_typed = {.name = "TypedArray", .super = OBJ, .size = sizeof(struct Typed)};
Ref N_Resources_obtainTypedArray__I(Ref o, int32_t id)
{
    const uint8_t *r = find(ARRAYS, 12, id); struct Typed *t = new_object(&K_typed);
    if (!r) plat_fatal("no array", "", id);
    t->v = (const int32_t *)(plat_pack + U32(r + 4)); t->n = U32(r + 8);
    return t;
}
int32_t N_TypedArray_getInt__I_I(Ref o, int32_t i, int32_t other) { struct Typed *t = NN(o); return i < t->n ? t->v[i] : other; }
int32_t N_TypedArray_getBoolean__I_Z(Ref o, int32_t i, int32_t other) { return N_TypedArray_getInt__I_I(o, i, other) != 0; }

/* ---- Preferences: a list of (size, kind, key, value) in memory that lasts ---- */

static Object the_preferences = {OBJ};
#define STORE 65532
/* A sum at the end, since what was in the memory before can be anything */
static uint32_t store_sum(void) { const uint32_t *w = plat_saves(); uint32_t n = 0x50524546; for (int i = 0; i < STORE / 4; i++) n = (n << 5 | n >> 27) + w[i]; return n; }
static uint8_t *entry(Ref key, int remove)
{
    uint8_t *s = plat_saves(), *p = s + 4; int n = LEN(key);
    static int looked;
    if (!looked++ && store_sum() != U32(s + STORE)) s[0] = 0;
    if (U32(s) != 0x53455250) { *(uint32_t *)s = 0x53455250; s[4] = s[5] = 0; }
    for (;;) {
        int size = p[0] | p[1] << 8;
        if (!size) return 0;
        int same = p[2] == n;
        for (int i = 0; same && i < n; i++) same = p[3 + i] == (uint8_t)((uint16_t *)DATA(key))[i];
        if (same) {
            if (!remove) return p + 3 + n;
            uint8_t *end = p; while (end[0] | end[1]) end += end[0] | end[1] << 8;
            memmove(p, p + size, end + 2 - (p + size));
            return 0;
        }
        p += size;
    }
}
static Ref put(Ref o, Ref key, const void *value, int bytes)
{
    entry(NN(key), 1);
    uint8_t *s = plat_saves(), *p = s + 4; while (p[0] | p[1]) p += p[0] | p[1] << 8;
    int n = LEN(key), size = 3 + n + bytes;
    if (p + size + 2 > s + STORE) { plat_log("preferences are full", "", bytes); return o; }
    p[0] = size; p[1] = size >> 8; p[2] = n;
    for (int i = 0; i < n; i++) p[3 + i] = ((uint16_t *)DATA(key))[i];
    if (bytes) memcpy(p + 3 + n, value, bytes);
    p[size] = p[size + 1] = 0;
    return o;
}
Ref N_Activity_getPreferences__I(Ref o, int32_t mode) { return &the_preferences; }
Ref N_SharedPreferences_edit__V(Ref o) { return &the_preferences; }
int32_t N_SharedPreferences_Editor_commit__V(Ref o) { *(uint32_t *)((char *)plat_saves() + STORE) = store_sum(); return 1; }
int32_t N_SharedPreferences_contains__String(Ref o, Ref k) { return entry(NN(k), 0) != 0; }
Ref N_SharedPreferences_Editor_putBoolean__String_Z(Ref o, Ref k, int32_t v) { return put(o, k, &v, 4); }
Ref N_SharedPreferences_Editor_putInt__String_I(Ref o, Ref k, int32_t v) { return put(o, k, &v, 4); }
Ref N_SharedPreferences_Editor_putFloat__String_F(Ref o, Ref k, float v) { return put(o, k, &v, 4); }
Ref N_SharedPreferences_Editor_putLong__String_J(Ref o, Ref k, int64_t v) { return put(o, k, &v, 8); }
Ref N_SharedPreferences_Editor_putString__String_String(Ref o, Ref k, Ref v)
{
    /* Its length first; then the text, where a byte array may hide */
    static uint16_t t[16384]; int n = MIN(LEN(v), 16000); t[0] = n; if (n) memcpy(t + 1, DATA(v), 2 * n);
    return put(o, k, t, 2 + 2 * n);
}
#define GET(type) uint8_t *p = entry(NN(k), 0); type v = other; if (p) memcpy(&v, p, sizeof v); return v
int32_t N_SharedPreferences_getInt__String_I(Ref o, Ref k, int32_t other) { GET(int32_t); }
int32_t N_SharedPreferences_getBoolean__String_Z(Ref o, Ref k, int32_t other) { GET(int32_t); }
float N_SharedPreferences_getFloat__String_F(Ref o, Ref k, float other) { GET(float); }
int64_t N_SharedPreferences_getLong__String_J(Ref o, Ref k, int64_t other) { GET(int64_t); }
Ref N_SharedPreferences_getString__String_String(Ref o, Ref k, Ref other)
{
    uint8_t *p = entry(NN(k), 0); if (!p) return other;
    int n = p[0] | p[1] << 8; Ref s = new_array(&K_java_lang_String, n); if (n) memcpy(DATA(s), p + 2, 2 * n); return s;
}

/* ---- Sound ---- */

static Object the_audio = {&K_android_media_AudioManager};
Ref N_Activity_getSystemService__String(Ref o, Ref name) { return &the_audio; }
void N_Activity_setVolumeControlStream__I(Ref o, int32_t s) { }
static int32_t level = 10;
int32_t N_AudioManager_getStreamMaxVolume__I(Ref o, int32_t s) { return 15; }
int32_t N_AudioManager_getStreamVolume__I(Ref o, int32_t s) { return level; }
void N_AudioManager_setStreamVolume__I_I_I(Ref o, int32_t s, int32_t v, int32_t f) { level = MAX(0, MIN(15, v)); }

struct Player { Object h; int32_t id; int8_t loop; Ref done; };
static const uint16_t refs_player[] = {offsetof(struct Player, done), 0};
DEFINE(media_MediaPlayer, "Landroid/media/MediaPlayer;", struct Player, refs_player);
#define PL(o) ((struct Player *)NN(o))
Ref runtime_roots[2]; /* the player that sounds */
const int runtime_root_count = 2;
#define now_playing runtime_roots[0]
Ref N_MediaPlayer_create__Context_I(Ref c, int32_t id) { struct Player *p = new_object(&K_android_media_MediaPlayer); p->id = id; return p; }
int32_t N_MediaPlayer_isPlaying__V(Ref o) { return now_playing == o && music_playing(); }
void N_MediaPlayer_pause__V(Ref o) { if (now_playing == o) music_pause(1); }
void N_MediaPlayer_prepare__V(Ref o) { }
static float player_volume = .6f;
void N_MediaPlayer_setLooping__Z(Ref o, int32_t v) { PL(o)->loop = v; }
void N_MediaPlayer_setOnCompletionListener__MediaPlayer_OnCompletionListener(Ref o, Ref l) { PL(o)->done = l; }
void N_MediaPlayer_setOnErrorListener__MediaPlayer_OnErrorListener(Ref o, Ref l) { }
void N_MediaPlayer_setVolume__F_F(Ref o, float l, float r) { player_volume = l; if (now_playing == o) music_volume(F2I(l * 256)); }
void N_MediaPlayer_start__V(Ref o)
{
    if (now_playing == o && music_paused()) { music_pause(0); return; }
    if (N_MediaPlayer_isPlaying__V(o)) return;
    const uint8_t *r = find(SOUNDS, 16, PL(o)->id); if (!r) return;
    now_playing = o; music_volume(F2I(player_volume * 256)); music_start(plat_pack + U32(r + 8), U32(r + 12), U32(r + 4), PL(o)->loop);
}
void N_MediaPlayer_stop__V(Ref o) { if (now_playing == o) { music_stop(); now_playing = 0; } }
void N_MediaPlayer_reset__V(Ref o) { N_MediaPlayer_stop__V(o); }
void N_MediaPlayer_release__V(Ref o) { N_MediaPlayer_stop__V(o); }
/* To be called between frames */
void sound_events(void)
{
    if (!now_playing || !music_ended()) return;
    struct Player *p = now_playing; now_playing = 0;
    if (p->done) M_SoundSupport_onCompletion(p->done, p);
}

void N_SoundPool_new__I_I_I(Ref o, int32_t n, int32_t s, int32_t q) { }
int32_t N_SoundPool_load__Context_I_I(Ref o, Ref c, int32_t id, int32_t p) { return id; }
int32_t N_SoundPool_unload__I(Ref o, int32_t id) { return 1; }
int32_t N_SoundPool_play__I_F_F_I_I_F(Ref o, int32_t id, float l, float r, int32_t p, int32_t loop, float rate)
{
    const uint8_t *s = find(SOUNDS, 16, id); return s ? effect_start(plat_pack + U32(s + 8), U32(s + 12), U32(s + 4), loop, F2I(l * 256)) : 0;
}
void N_SoundPool_stop__I(Ref o, int32_t s) { effect_stop(s); }
void N_SoundPool_pause__I(Ref o, int32_t s) { effect_pause(s, 1); }
void N_SoundPool_resume__I(Ref o, int32_t s) { effect_pause(s, 0); }
void N_SoundPool_setVolume__I_F_F(Ref o, int32_t s, float l, float r) { effect_volume(s, F2I(l * 256)); }
void N_SoundPool_release__V(Ref o) { effects_stop(); }

/* ---- The rest ---- */

int32_t N_Log_d__String_String(Ref a, Ref b) { return 0; }
int32_t N_Log_e__String_String(Ref a, Ref b) { return 0; }
int32_t N_Process_myPid__V(void) { return 1; }
void N_Process_killProcess__I(int32_t p) { plat_exit(); }
void N_Activity_finish__V(Ref o) { plat_exit(); }
#define NOTHING(f, ...) void f(__VA_ARGS__) { }
NOTHING(N_Activity_new__V, Ref o) NOTHING(N_Activity_onCreate__Bundle, Ref o, Ref b) NOTHING(N_Activity_onStart__V, Ref o) NOTHING(N_Activity_onResume__V, Ref o)
NOTHING(N_Activity_onPause__V, Ref o) NOTHING(N_Activity_onStop__V, Ref o) NOTHING(N_Activity_onRestart__V, Ref o) NOTHING(N_Activity_onDestroy__V, Ref o)
NOTHING(N_Activity_removeDialog__I, Ref o, int32_t i) NOTHING(N_Activity_setContentView__View, Ref o, Ref v) NOTHING(N_Activity_setRequestedOrientation__I, Ref o, int32_t i)
NOTHING(N_Activity_showDialog__I, Ref o, int32_t i) NOTHING(N_Activity_onConfigurationChanged__Configuration, Ref o, Ref c) NOTHING(N_Window_setFlags__I_I, Ref o, int32_t a, int32_t b)
int32_t N_Activity_requestWindowFeature__I(Ref o, int32_t i) { return 1; }
int32_t N_Activity_isFinishing__V(Ref o) { return 0; }
int32_t N_Activity_onKeyDown__I_KeyEvent(Ref o, int32_t k, Ref e) { return 0; }
int32_t N_Activity_onKeyUp__I_KeyEvent(Ref o, int32_t k, Ref e) { return 0; }
Ref N_Activity_getWindow__V(Ref o) { return &the_resources; }
Ref N_Activity_getPackageManager__V(Ref o) { return &the_resources; }
int32_t N_PackageManager_hasSystemFeature__String(Ref o, Ref s) { return 0; }
void N_SurfaceView_new__Context(Ref o, Ref c) { ((struct X_SurfaceView *)o)->context = c; }
Ref N_SurfaceView_getContext__V(Ref o) { return ((struct X_SurfaceView *)NN(o))->context; }
static const uint16_t refs_view[] = {offsetof(struct X_SurfaceView, context), 0};
const Class K_android_view_SurfaceView = {.name = "SurfaceView", .super = OBJ, .size = sizeof(struct X_SurfaceView), .refs = refs_view};
int32_t N_SurfaceView_getWidth__V(Ref o) { return 320; }
int32_t N_SurfaceView_getHeight__V(Ref o) { return 240; }
Ref N_SurfaceView_getHolder__V(Ref o) { return &the_resources; }
NOTHING(N_SurfaceView_onAttachedToWindow__V, Ref o) NOTHING(N_SurfaceView_onDetachedFromWindow__V, Ref o) NOTHING(N_SurfaceView_onMeasure__I_I, Ref o, int32_t a, int32_t b)
NOTHING(N_SurfaceView_onWindowVisibilityChanged__I, Ref o, int32_t v) NOTHING(N_SurfaceView_setFocusableInTouchMode__Z, Ref o, int32_t v) NOTHING(N_SurfaceView_setFocusable__Z, Ref o, int32_t v)
NOTHING(N_SurfaceView_setOnTouchListener__View_OnTouchListener, Ref o, Ref l) NOTHING(N_SurfaceHolder_addCallback__SurfaceHolder_Callback, Ref o, Ref c) NOTHING(N_SurfaceHolder_setFormat__I, Ref o, int32_t f)
NOTHING(N_Thread_new__V, Ref o) NOTHING(N_Thread_start__V, Ref o) NOTHING(N_Thread_join__V, Ref o)
/* The main loop below takes the place of the app's thread. Its waits come here. */
void wait_and_listen(int ms);
void N_Object_wait__J(Ref o, int64_t ms) { wait_and_listen(ms); }
void N_Thread_sleep__J(int64_t ms) { wait_and_listen(ms); }
uint16_t *bitmap_pixels(Ref b) { return B(b)->px; }
DEFINE(graphics_Paint_FontMetrics, "Landroid/graphics/Paint$FontMetrics;", struct X_Paint_FontMetrics, 0);
DEFINE(graphics_Rect, "Landroid/graphics/Rect;", struct X_Rect, 0);
