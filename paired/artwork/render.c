/* Optional offline artwork build. Use Digamma PC's exact phone drawing
 * primitives, fonts and palette order. SPDX-License-Identifier: GPL-3.0-only */
/* Give the unused player entry point internal linkage so its emulator
 * dependencies are omitted from this standalone program. */
#include <stdint.h>
struct ui;
struct digamma_video;
static const uint8_t *view_draw(const struct ui *, struct digamma_video);
#include <view.c>
#include <gdiplus.h>

/* The view allocates a DIB and fonts. This tool never opens game skins. */
int pc_skins_init(void) { return 1; }
void pc_skins_destroy(void) {}

static const struct {
    const wchar_t *file, *art;
} variants[MENU_STYLES] = {
    [IPHONE]           = {L"iphone",           L"iphone"},
    [IPHONE_DARK]      = {L"iphone-dark",      L"iphone"},
    [LIQUID_GLASS]     = {L"liquid-glass",     L"glass"},
    [LIQUID_GLASS_DARK]= {L"liquid-glass-dark",L"glass"},
    [GOLDEN_HOUR]      = {L"golden-hour",      L"golden"},
    [VICE_PINK]        = {L"vice-pink",        L"vice"},
    [GOLDEN_HOUR_DARK] = {L"golden-hour-dark", L"golden"},
    [VICE_PINK_DARK]   = {L"vice-pink-dark",   L"vice"},
};

static void draw_page(void)
{
    face = fonts[is_glass(style)];
    look = &palettes[style];
    if (is_coast(style)) coast_background();
    else if (is_glass(style)) {
        make_glass(style == LIQUID_GLASS_DARK);
        if (!glass) exit(1);
        memcpy(pixels,glass->full,sizeof glass->full);
    } else box(0,0,432,768,0,look->background);

    /* Wordmark drawn separately. The footer uses the library's six system
     * badges and the same native panels as the menu. */
    if (is_glass(style)) lens(36,622,360,70,32,0);
    else if (is_coast(style)) coast_panel(36,622,360,70,22,0);
    else round_box(36,622,360,70,20,look->panel);
    for (int i=0; i<6; ++i) badge(76+i*56,657,i,PAD,0,i);

    COLORREF text = look->text, accent = look->accent;
    if (style == VICE_PINK) accent = INK(0x48134b);
    /* A fine keyline keeps the subtitle legible over the palms and waves. */
    COLORREF edge = style == GOLDEN_HOUR ? INK(0xffb277) : look->background;
    /* DrawText centers the original advance, before character spacing. */
    const int centered = -10;
    SetTextCharacterExtra(dc,2);
    if (is_coast(style) || is_glass(style)) {
        for (int d=-1;d<=1;++d) {
            label(centered+d,472,432,30,BRAND,edge,"MULTI-SYSTEM EMULATOR",DT_CENTER);
            label(centered+d,474,432,30,BRAND,edge,"MULTI-SYSTEM EMULATOR",DT_CENTER);
        }
    }
    label(centered,473,432,30,BRAND,text,"MULTI-SYSTEM EMULATOR",DT_CENTER);
    SetTextCharacterExtra(dc,1);
    if (is_glass(style))
        label(-3,511,432,28,SMALL,look->background,"for iFruit OS",DT_CENTER);
    label(-3,510,432,28,SMALL,accent,"for iFruit OS",DT_CENTER);
    SetTextCharacterExtra(dc,0);
    box(90,524,60,1,0,accent);
    box(282,524,60,1,0,accent);
    GdiFlush();
}

#define CHECK(call) do { GpStatus code = (call); if (code != Ok) { \
    fprintf(stderr, "%s failed with GDI+ status %d\n", #call, code); exit(1); } } while(0)

static void export_page(void)
{
    static const CLSID png = {0x557cf406,0x1a04,0x11d3,{0x9a,0x73,0,0,0xf8,0x1e,0xf3,0x2e}};
    wchar_t path[128];
    GpImage *logo;
    GpBitmap *page;
    GpGraphics *g;
    UINT width,height;
    swprintf(path,128,L"paired/artwork/%ls.png",variants[style].art);
    CHECK(GdipLoadImageFromFile(path,&logo));
    CHECK(GdipGetImageWidth(logo,&width));
    CHECK(GdipGetImageHeight(logo,&height));
    CHECK(GdipCreateBitmapFromScan0(PC_WIDTH,PC_HEIGHT,4*PC_WIDTH,PixelFormat32bppRGB,pixels,&page));
    CHECK(GdipGetImageGraphicsContext((GpImage*)page,&g));
    CHECK(GdipSetInterpolationMode(g,InterpolationModeHighQualityBicubic));
    CHECK(GdipSetPixelOffsetMode(g,PixelOffsetModeHalf));
    /* Allow the soft glints in the transparent margin to breathe. */
    int w = 784, h = (w*height+width/2)/width;
    CHECK(GdipDrawImageRectI(g,logo,(PC_WIDTH-w)/2+8,984-h,w,h));
    CHECK(GdipDeleteGraphics(g));
    CHECK(GdipDisposeImage(logo));
    swprintf(path,128,L"paired/assets/intro/%ls.png",variants[style].file);
    CHECK(GdipSaveImageToFile((GpImage*)page,path,&png,NULL));
    CHECK(GdipDisposeImage((GpImage*)page));
}

int main(void)
{
    ULONG_PTR token;
    GdiplusStartupInput input = {.GdiplusVersion=1};
    CHECK(GdiplusStartup(&token,&input,NULL));
    if (!view_init()) return 1;
    for (style=0;style<MENU_STYLES;++style) {
        draw_page();
        export_page();
    }
    view_destroy();
    GdiplusShutdown(token);
    return 0;
}
