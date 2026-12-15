/* Native launch artwork for Spotiϝy and Plex. The background, fonts and
 * panels are rendered by the Windows phone UI itself. GPL-3.0-only. */
#include <stdint.h>
struct ui;
struct digamma_video;
static const uint8_t *view_draw(const struct ui *, struct digamma_video);
#include <view.c>
#include <gdiplus.h>

int pc_skins_init(void) { return 1; }
void pc_skins_destroy(void) {}

#define CHECK(call) do { GpStatus code = (call); if (code != Ok) { \
    fprintf(stderr, "%s failed with GDI+ status %d\n", #call, code); exit(1); } } while (0)

static const struct {
    const wchar_t *slug;
    ARGB edge, highlight, depth;
} themes[MENU_STYLES] = {
    [IPHONE]           = {L"iphone",            0xff07449c,0xff8bceff,0xff14275b},
    [IPHONE_DARK]      = {L"iphone-dark",       0xff2a8cff,0xff9bdfff,0xff071a43},
    [LIQUID_GLASS]     = {L"liquid-glass",      0xff06cdff,0xff6affef,0xff0d265f},
    [LIQUID_GLASS_DARK]= {L"liquid-glass-dark", 0xff9c68ff,0xff8ffaff,0xff211062},
    [GOLDEN_HOUR]      = {L"golden-hour",       0xffffb42a,0xffffd071,0xff5d1532},
    [GOLDEN_HOUR_DARK] = {L"golden-hour-dark",  0xffff9737,0xffffd282,0xff470f23},
    [VICE_PINK]        = {L"vice-pink",         0xffea3597,0xffffb6df,0xff460943},
    [VICE_PINK_DARK]   = {L"vice-pink-dark",    0xffff39a9,0xffffafd2,0xff46092e},
};

static void background(void)
{
    face = fonts[is_glass(style)];
    look = &palettes[style];
    if (is_coast(style)) coast_background();
    else if (is_glass(style)) {
        make_glass(style == LIQUID_GLASS_DARK);
        if (!glass) exit(1);
        memcpy(pixels, glass->full, sizeof glass->full);
    } else box(0,0,432,768,0,look->background);
    GdiFlush();
}

/* Each app leaves a different signature on the same native lower panel. */
static void signature(int music)
{
    if (is_glass(style)) lens(56,627,320,60,28,0);
    else if (is_coast(style)) coast_panel(56,627,320,60,20,0);
    else round_box(56,627,320,60,20,look->panel);
    COLORREF ink = look->accent;
    if (music) {
        static const int heights[] = {
            4,7,5,10,8,19,25,12,21,15,9,14,7,6,9,14,20,9,6,14,21,31,23,14,
            25,37,28,13,8,19,12,6,5,9,16,10,18,27,21,15,7,14,8,5,9,6,4
        };
        for (int i = 0; i < (int)ARRAYSIZE(heights); i++) {
            int h = heights[i];
            blend_surface(76+6*i,657-h/2,4,h,2,2,ink,ink,120+min(136,h*6));
        }
    } else {
        /* Five successive frames of sunset on the water. */
        for (int x=83; x<350; x+=9) {
            round_box(x,636,4,3,1,ink);
            round_box(x,675,4,3,1,ink);
        }
        for (int i=0; i<5; i++) {
            int x=83+i*54;
            GdiFlush();
            for (int j=0; j<56; j++) for (int k=0; k<100; k++) {
                float u=k/100.f, v=j/56.f;
                float dx=k-46-i*3, dy=j-15-i*5;
                float strength = .18f+.35f*v;
                strength += unit(12-sqrtf(dx*dx+dy*dy))*.72f;
                if (v > .68f) strength = .33f+.3f*(j%7==0);
                if (v > .55f+.17f*sinf(7*u+i*.2f)+.06f*cosf(19*u)) strength *= .36f;
                if (v > .78f+.15f*cosf(6*u+i*.3f)) strength *= .24f;
                uint32_t *p=(uint32_t *)pixels+(1286+j)*PC_WIDTH+x*2+k;
                *p=tint(*p,INK(ink),strength);
            }
        }
    }
}

static void caption(int music)
{
    const char *text = music ? "MUSIC PLAYER" : "MOVIES & TV";
    COLORREF accent = style==VICE_PINK ? INK(0x48134b) : look->accent;
    COLORREF edge = style==GOLDEN_HOUR ? INK(0xffb277) : look->background;
    SetTextCharacterExtra(dc,5);
    int left = -(int)strlen(text)*5/4;
    if (is_coast(style) || is_glass(style)) {
        for (int d=-1;d<=1;d++) {
            label(left+d,487,432,30,BRAND,edge,text,DT_CENTER);
            label(left+d,489,432,30,BRAND,edge,text,DT_CENTER);
        }
    }
    label(left,488,432,30,BRAND,look->text,text,DT_CENTER);
    SetTextCharacterExtra(dc,1);
    if (is_glass(style))
        label(-3,527,432,28,SMALL,look->background,"for iFruit OS",DT_CENTER);
    label(-3,526,432,28,SMALL,accent,"for iFruit OS",DT_CENTER);
    SetTextCharacterExtra(dc,0);
    box(90,540,60,1,0,accent);
    box(282,540,60,1,0,accent);
    GdiFlush();
}

static void stroke(GpGraphics *g, GpPath *path, float width, ARGB color)
{
    GpPen *pen;
    CHECK(GdipCreatePen1(color,width,UnitPixel,&pen));
    CHECK(GdipSetPenLineJoin(pen,LineJoinRound));
    CHECK(GdipDrawPath(g,pen,path));
    CHECK(GdipDeletePen(pen));
}

/* Build the logo from a real outline, including lowercase Greek digamma
 * (U+03DD). The phone's home-screen label font lacks that glyph. */
static void wordmark(GpGraphics *g, int music)
{
    GpFontFamily *family;
    GpStringFormat *format;
    GpPath *path;
    GpMatrix *scale;
    GpRectF bounds = {0}, layout = {0};
    CHECK(GdipCreateFontFamilyFromName(L"Segoe UI Black",NULL,&family));
    CHECK(GdipStringFormatGetGenericTypographic(&format));
    CHECK(GdipCreatePath(FillModeWinding,&path));
    /* Space the glyph outlines rather than relying on fallback kerning.
     * The digamma bar otherwise merges with the y once the trim is added. */
    const wchar_t *title = music ? L"Spoti\u03ddy" : L"Plex";
    float left = 0;
    for (int i=0; title[i]; ++i) {
        GpPath *letter;
        GpMatrix *place;
        CHECK(GdipCreatePath(FillModeWinding,&letter));
        CHECK(GdipAddPathString(letter,title+i,1,family,FontStyleRegular,200,&layout,format));
        CHECK(GdipGetPathWorldBounds(letter,&bounds,NULL,NULL));
        CHECK(GdipCreateMatrix2(1,0,0,1,left-bounds.X,0,&place));
        CHECK(GdipTransformPath(letter,place));
        CHECK(GdipAddPathPath(path,letter,0));
        left += bounds.Width + (music ? 13 : 11);
        CHECK(GdipDeleteMatrix(place));
        CHECK(GdipDeletePath(letter));
    }
    CHECK(GdipGetPathWorldBounds(path,&bounds,NULL,NULL));
    float h = music ? 174 : 162, w = music ? 660 : 469;
    float x=(PC_WIDTH-w)/2, y=music ? 759 : 767;
    float sx=w/bounds.Width, sy=h/bounds.Height;
    CHECK(GdipCreateMatrix2(sx,0,0,sy,x-sx*bounds.X,y-sy*bounds.Y,&scale));
    CHECK(GdipTransformPath(path,scale));
    CHECK(GdipDeleteMatrix(scale));
    CHECK(GdipDeleteStringFormat(format));
    CHECK(GdipDeleteFontFamily(family));

    ARGB depth = themes[style].depth, edge = themes[style].edge;
    ARGB shine = themes[style].highlight;
    CHECK(GdipTranslateWorldTransform(g,0,9,MatrixOrderAppend));
    stroke(g,path,15,depth);
    CHECK(GdipResetWorldTransform(g));
    stroke(g,path,16,depth);
    stroke(g,path,10,edge);
    stroke(g,path,5,0xfff7fbff);
    GpLineGradient *brush;
    GpRectF rect = {x,y-1,w,h+2};
    ARGB colors[] = {0xffffffff,shine,0xfff0faff,0xffffffff,depth,edge,shine,0xffffffff,shine};
    REAL stops[] = {0,.12f,.36f,.485f,.5f,.58f,.70f,.86f,1};
    CHECK(GdipCreateLineBrushFromRect(&rect,0xffffffff,depth,LinearGradientModeVertical,
                                      WrapModeTileFlipY,&brush));
    CHECK(GdipSetLinePresetBlend(brush,colors,stops,ARRAYSIZE(colors)));
    CHECK(GdipFillPath(g,(GpBrush*)brush,path));
    CHECK(GdipDeleteBrush((GpBrush*)brush));
    CHECK(GdipDeletePath(path));
}

static void logo(GpGraphics *g, const wchar_t *name)
{
    wchar_t file[128];
    swprintf(file,128,L"paired/assets/icons/%ls/%ls.rgba",name,themes[style].slug);
    FILE *in=_wfopen(file,L"rb");
    static uint8_t rgba[256*256*4];
    if (!in || fread(rgba,1,sizeof rgba,in) != sizeof rgba || fgetc(in)!=EOF) {
        fwprintf(stderr,L"Missing or invalid phone artwork %ls\n",file);
        exit(1);
    }
    fclose(in);
    for (size_t i=0; i<sizeof rgba; i+=4) {
        uint8_t r=rgba[i];
        rgba[i]=rgba[i+2];
        rgba[i+2]=r;
    }
    GpBitmap *icon;
    CHECK(GdipCreateBitmapFromScan0(256,256,4*256,PixelFormat32bppARGB,rgba,&icon));
    CHECK(GdipDrawImageRectI(g,(GpImage*)icon,172,190,520,520));
    CHECK(GdipDisposeImage((GpImage*)icon));
}

static void render(int music)
{
    static const CLSID png = {0x557cf406,0x1a04,0x11d3,{0x9a,0x73,0,0,0xf8,0x1e,0xf3,0x2e}};
    const wchar_t *app = music ? L"spotify" : L"plex";
    wchar_t output[128];
    GpBitmap *page;
    GpGraphics *g;
    background();
    signature(music);
    caption(music);
    CHECK(GdipCreateBitmapFromScan0(PC_WIDTH,PC_HEIGHT,4*PC_WIDTH,PixelFormat32bppRGB,pixels,&page));
    CHECK(GdipGetImageGraphicsContext((GpImage*)page,&g));
    CHECK(GdipSetSmoothingMode(g,SmoothingModeAntiAlias));
    CHECK(GdipSetInterpolationMode(g,InterpolationModeHighQualityBicubic));
    CHECK(GdipSetPixelOffsetMode(g,PixelOffsetModeHalf));
    logo(g,app);
    wordmark(g,music);
    CHECK(GdipDeleteGraphics(g));
    swprintf(output,128,L"paired/assets/intro/%ls/%ls.png",app,themes[style].slug);
    CHECK(GdipSaveImageToFile((GpImage*)page,output,&png,NULL));
    CHECK(GdipDisposeImage((GpImage*)page));
}

int main(void)
{
    ULONG_PTR token;
    GdiplusStartupInput input = {.GdiplusVersion=1};
    CHECK(GdiplusStartup(&token,&input,NULL));
    if (!view_init()) return 1;
    for (style=0;style<MENU_STYLES;style++) {
        render(1);
        render(0);
    }
    view_destroy();
    GdiplusShutdown(token);
    return 0;
}
