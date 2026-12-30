/* The app: its main loop, and the click wheel in place of the touch screen.
 *
 * Playing:  finger on the wheel = walk that way      centre = change character
 *           MENU, PLAY = pause                       MENU held = leave the game
 * Menus:    turn = choose     centre, PLAY = accept   << >> = change a value
 *           MENU = back
 * Scenes:   any button = go on
 */
#include "game.h"
#include "plat.h"
#include "mixer.h"

#define W 320
#define H 240
enum { UP_KEY = 6, PAGE_LEFT = 4, PAGE_RIGHT = 5, ACCEPT = 8, BACK = 9 };
uint16_t *bitmap_pixels(Ref);
void sound_events(void);

static Ref activity;
static struct C_Engine *engine;
static uint16_t screen[W * H];

/* ---- Memory for pictures ---- */

#ifdef TEST_MALLOC
void *malloc(size_t); void free(void *);
static void pictures_start(char *memory, uint32_t size) { }
void *big_alloc(uint32_t n) { return malloc(n); }
void big_free(void *p) { free(p); }
uint32_t pictures_used(void) { return 0; }
#else

typedef struct Block { uint32_t size, used; struct Block *next; uint32_t pad[8 - 2 - sizeof(void *) / 4]; } Block; /* 32 bytes */
static Block *blocks;
static void pictures_start(char *memory, uint32_t size) { blocks = (Block *)memory; *blocks = (Block){(size - sizeof(Block)) & ~31u}; }
void *big_alloc(uint32_t n)
{
    n = (n + 31) & ~31u;
    for (Block *b = blocks; b; b = b->next) {
        if (b->used) continue;
        while (b->next && !b->next->used) { b->size += b->next->size + sizeof(Block); b->next = b->next->next; }
        if (b->size < n) continue;
        if (b->size >= n + 2 * sizeof(Block)) {
            Block *r = (Block *)((char *)(b + 1) + n);
            *r = (Block){b->size - n - sizeof(Block), 0, b->next}; b->size = n; b->next = r;
        }
        b->used = 1;
        return b + 1;
    }
    return 0;
}
void big_free(void *p) { if (p) ((Block *)p)[-1].used = 0; }
uint32_t pictures_used(void) { uint32_t n = 0; for (Block *b = blocks; b; b = b->next) if (b->used) n += b->size; return n; }
#endif

/* ---- What the screen has to choose from ---- */

typedef struct { int a, b; } Choice; /* places in the list of rectangles; b = right half or -1 */
static Choice choices[40];
static int count, cursor, previous_page, next_page, scroll_up, scroll_down;
static Ref first_rect;
static int first_count;

static struct C_Rectangle *rect(int i) { return N_ArrayList_get__I(engine->f_touchButton_rects, i); }
static int key(int i) { return N_Integer_intValue__V(N_ArrayList_get__I(engine->f_touchButton_key, i)); }

static void look(void)
{
    static int8_t taken[64];
    int n = engine->f_nTouchButtons;
    if (n > 64) n = 64;
    count = 0; previous_page = next_page = scroll_up = scroll_down = -1;
    if (!n) { first_rect = 0; return; }
    memset(taken, 0, sizeof taken);
    int things = N_Vector_size__V(S_myState_currentGUIObjects);
    for (int t = 0; t < things; t++) {
        Ref o = N_Vector_elementAt__I(S_myState_currentGUIObjects, t);
        if (!o || !is(o, &K_com_joycogames_vampy_menu)) continue;
        struct C_menu *m = o; int at = m->f_touchButtons_relativePos;
        for (int i = 0; i < m->f_nVisibleOptions && count < 40; i++) {
            Choice c = {at + i, -1};
            if (m->f_variable) c = (Choice){at + 2 * i, at + 2 * i + 1};
            if (c.a >= n || c.b >= n) break;
            taken[c.a] = 1; if (c.b >= 0) taken[c.b] = 1;
            choices[count++] = c;
        }
        if (m->f_scroll) {
            scroll_up = at + m->f_upButtonId; scroll_down = at + m->f_downButtonId;
            if (scroll_down >= n) scroll_up = scroll_down = -1;
            else taken[scroll_up] = taken[scroll_down] = 1;
        }
    }
    for (int i = 0; i < n; i++) {
        int k = key(i);
        if (k == PAGE_LEFT) previous_page = i;
        else if (k == PAGE_RIGHT) next_page = i;
        else if (!taken[i] && count < 40) choices[count++] = (Choice){i, -1};
    }
    if (first_rect != (Ref)rect(0) || first_count != n) { first_rect = rect(0); first_count = n; cursor = ((struct C_Game *)engine->f_myGame)->f_currentStateId == 0 ? count - 1 : 0; }
    if (cursor >= count) cursor = count ? count - 1 : 0;
}

/* ---- Touching ---- */

static int touching, touch_frame, touch_x, touch_y; /* 1 = a button of the screen, 2 = change character, 3 = held by the user */
static uint32_t touch_time;

static void touch(int down)
{
    struct C_Engine *e = engine;
    e->f_touchAction = down ? 2 : 1; e->f_touchX = touch_x; e->f_touchY = touch_y;
    M_MultiTouchEvent_reset(NN(e->f_currentMultiTouchEvent));
    if (down) M_Engine_pointerPressed(e, touch_x, touch_y, 0); else M_Engine_pointerReleased(e, touch_x, touch_y, 0);
    M_Engine_mngTouchButtonsEvents(e);
    /* The other listener is the game: walk() does its work */
    Ref l = e->f_myTouchListener;
    if (down && l && is(l, &K_com_joycogames_vampy_logoState)) M_logoState_touchPressed(l, e->f_currentMultiTouchEvent);
}
static void begin(int what) { touching = what; touch_frame = engine->f_frame; touch_time = plat_ms(); }
static void tap(int i)
{
    if (i < 0) return;
    struct C_Rectangle *r = rect(i);
    touch_x = (r->f_x1 + r->f_x2) / 2; touch_y = (r->f_y1 + r->f_y2) / 2;
    begin(1); touch(1);
}

/* ---- The wheel ---- */

static int buttons, finger = -1, turned, way = -1;
static uint32_t menu_since;
static int menu_counts;

static void walk(struct C_gameState *g, int at)
{
    static const double x[] = {0, .70710678, 1, .70710678, 0, -.70710678, -1, -.70710678};
    if (at < 0) { way = -1; M_gameState_resetVectorMov(g); return; }
    if (way >= 0) {
        /* A direction holds a bit more than its part of the wheel */
        int far = (at - way * 12 + 96 + 48) % 96 - 48;
        if (far > 8 || far < -8) way = -1;
    }
    if (way < 0) way = (at + 6) / 12 % 8;
    g->f_vector_xmov = x[way] * 40; g->f_vector_ymov = -x[(way + 2) % 8] * 40;
}

static void step(int by)
{
    if (count > 1 || scroll_up >= 0) {
        int to = cursor + by;
        if (to >= 0 && to < count) cursor = to;
        else if (scroll_up >= 0) tap(by < 0 ? scroll_up : scroll_down);
    } else if (next_page >= 0) tap(by < 0 ? previous_page : next_page);
}

static void input(void)
{
    if (!engine->f_myGame || !((struct C_Game *)engine->f_myGame)->f_currentState) return;
    int at, now = plat_buttons(&at), pressed = now & ~buttons; buttons = now;
    if (at >= 0 && finger >= 0) turned += (at - finger + 96 + 48) % 96 - 48; else turned = 0;
    finger = at;

    if (pressed & B_MENU) { menu_since = plat_ms(); menu_counts = 1; }
    if (!(now & B_MENU)) menu_counts = 0;
    if (menu_counts && plat_ms() - menu_since > 2500) plat_exit();

    if (touching == 3 ? !(now & 31) : touching && (engine->f_frame != touch_frame || plat_ms() - touch_time > 100)) {
        int what = touching; touching = 0;
        if (what == 1) touch(0);
        else if (what == 2) engine->f_PadSOFTRIGHT = 0;
        else engine->f_touchAction = 1;
    }
    struct C_gameState *g = S_GameObject_gameState;
    int playing = g && !engine->f_nTouchButtons && M_gameState_canMovePlayer(g);
    if (playing) walk(g, at); else way = -1;
    if (touching) { if (playing) turned = 0; return; }

    if (engine->f_nTouchButtons) {
        look();
        if (turned >= 8 || turned <= -8) { int by = turned > 0 ? 1 : -1; turned -= 8 * by; if (turned > 16 || turned < -16) turned = 16 * by; step(by); }
        else if (pressed & (B_CENTRE | B_PLAY)) { if (count) tap(choices[cursor].b >= 0 ? choices[cursor].b : choices[cursor].a); }
        else if (pressed & (B_LEFT | B_RIGHT)) {
            int right = !!(pressed & B_RIGHT);
            if (count && choices[cursor].b >= 0) tap(right ? choices[cursor].b : choices[cursor].a);
            else if (next_page >= 0) tap(right ? next_page : previous_page);
            else step(right ? 1 : -1);
        } else if (pressed & B_MENU) {
            for (int i = 0; i < engine->f_nTouchButtons; i++) if (key(i) == BACK) { tap(i); return; }
            if (g && S_myState_inGameMenu) {
                Ref m = N_Vector_size__V(S_myState_currentGUIObjects) ? N_Vector_elementAt__I(S_myState_currentGUIObjects, 0) : 0;
                if (m && is(m, &K_com_joycogames_vampy_menu)) M_gameState_menuOptionReleased(g, m, 0);
            } else M_MyActivity_onBackPressed(activity);
        }
        return;
    }
    first_rect = 0; turned = 0;
    if (playing) {
        if (pressed & (B_MENU | B_PLAY)) M_MyActivity_onBackPressed(activity);
        else if (pressed & B_CENTRE) { begin(2); engine->f_PadSOFTRIGHT = 1; }
    } else if (pressed) { begin(3); engine->f_touchAction = 2; }
}

void wait_and_listen(int ms)
{
    uint32_t start = plat_ms();
    for (;;) {
        sound_work(); sound_events(); input();
        int left = ms - (int)(plat_ms() - start);
        if (left <= 0) return;
        plat_wait(left < 5 ? left : 5);
    }
}

/* The end of each frame, 33 ms after the last one. The buttons are looked at
 * here even if it is late: only here, because the app takes note of them next. */
void M_Engine_waitFrame(Ref o)
{
    static uint32_t last;
    int left = 33 - (int)(plat_ms() - last);
    wait_and_listen(left > 33 ? 33 : left);
    last = plat_ms();
}

/* The kinds of pad of the options menu do not exist here */
const char *other_text(int id) { return id >= 0x7f0600c2 && id <= 0x7f0600c4 ? "RULETA" : 0; }

/* The pad and its buttons are not needed: outside the screen */
void M_gameState_initTouchButtons(Ref o)
{
    struct C_gameState *g = NN(o);
    Ref *all[] = {&g->f_touchButtons_x, &g->f_touchButtons_y, &g->f_touchButtons_w, &g->f_touchButtons_h};
    for (int i = 0; i < 4; i++) {
        Ref a = new_array(&K_AI, 2); *all[i] = a;
        ((int32_t *)DATA(a))[0] = ((int32_t *)DATA(a))[1] = i < 2 ? -1000 : 0;
    }
    g->f_touchPad_xo = g->f_touchPad_yo = -1000;
    g->f_motionEvent = g->f_buttonEvent = 0;
}

static void bar(int x1, int y1, int x2, int y2, uint16_t c)
{
    if (x1 < 0) x1 = 0;
    if (y1 < 0) y1 = 0;
    if (x2 > W) x2 = W;
    if (y2 > H) y2 = H;
    for (int y = y1; y < y2; y++) for (int x = x1; x < x2; x++) screen[y * W + x] = c;
}
static void frame(int x1, int y1, int x2, int y2, int thick, uint16_t c)
{
    bar(x1, y1, x2, y1 + thick, c); bar(x1, y2 - thick, x2, y2, c);
    bar(x1, y1, x1 + thick, y2, c); bar(x2 - thick, y1, x2, y2, c);
}
void M_Engine_refreshScreen(Ref o)
{
    struct C_Engine *e = NN(o); uint16_t *p = bitmap_pixels(((struct C_GraphicsSupport *)NN(e->f_gs))->f_bufferedBitmap);
    if (e->f_nTouchButtons) {
        look();
        if (count) {
            struct C_Rectangle *a = rect(choices[cursor].a), *b = choices[cursor].b >= 0 ? rect(choices[cursor].b) : a;
            int x1 = a->f_x1, y1 = a->f_y1, x2 = b->f_x2, y2 = b->f_y2;
            if (x2 - x1 < W - 20 || y2 - y1 < H - 20) {
                memcpy(screen, p, sizeof screen); p = screen;
                frame(x1 - 3, y1 - 3, x2 + 3, y2 + 3, 4, 0);
                frame(x1 - 2, y1 - 2, x2 + 2, y2 + 2, 2, 0xFFE0);
            }
        }
    }
    plat_show(p);
}

/* memory: for objects and pictures. Never returns: it ends with plat_exit. */
_Noreturn void app_main(char *memory, uint32_t size, uint32_t for_objects)
{
    uintptr_t here[4];
    heap_start(memory, for_objects, here + 4);
    pictures_start(memory + for_objects, size - for_objects);
    sound_reset();
    activity = new_object(&K_com_joycogames_vampy_MyActivity);
    M_MyActivity_new(activity);
    M_MyActivity_onCreate(activity, 0);
    engine = ((struct C_MyActivity *)activity)->f_g;
    M_MyActivity_onStart(activity);
    M_MyActivity_onResume(activity);
    M_MyActivity_onSurfaceCreated(activity);
    M_MyActivity_onSurfaceChanged(activity);
    for (;;) {
        S_GameObject_controlMode = 1;
        M_Engine_tick(engine);
        sound_work(); sound_events();
    }
}
