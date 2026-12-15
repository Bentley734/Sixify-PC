# Digamma PC splash artwork

The built-in imagegen tool made four transparent foregrounds from the supplied Digamma splash. Each light and dark pair shares a foreground. The PC menu renderer supplies the backgrounds, type and six system badges. All eight launch screens are 864 × 1536 pixels.

The PNGs in [assets/intro](../assets/intro) are ready to embed. Run [render.ps1](render.ps1) with the Digamma PC source and toolchain in a sibling Digamma checkout to regenerate them and the [preview](../../docs/pc-splashes.png). An ordinary PC build uses the checked-in images directly.

## Prompts

The Vice Pink pass used the original Digamma JPEG. The other passes used the resulting transparent [vice.png](vice.png). All four used transparent output.

### [Vice Pink](vice.png)

Use case: background-extraction and precise color variant for native app UI. Image 1 is the user's original Digamma phone splash, the edit target. Isolate its central glossy circular F emblem together with the exact bold chrome "DIGAMMA" title immediately below. Return only this pair as a single transparent, tightly framed near-square foreground asset. Keep their original relative sizes with the badge about 85% of the word width and a small clear gap. Keep the exact geometry of the angular F, the visible palm silhouettes INSIDE the F and disc, the circular concentric thin polished rim, controlled highlights, crisp, bold, beveled uppercase lettering spelling exactly DIGAMMA (D I G A M M A). Preserve the outlines defining each letter and high contrast on both light and dark wallpapers. No cropping, center the pair, close 4% transparent margin. Use real alpha for all space outside the circle and title including letter counters. Completely remove the background, scenery and exterior palms, floor, tiny icons, progress bar and all text except DIGAMMA. No border around the whole graphic, no additional marks, no checkerboard. The app draws its own wallpaper and subtitle. Color direction for these two elements only: Miami Vice pink. Hot rose-pink #ff5c9b sunset with candy pink highlights, fuchsia and ultraviolet inside the F, mulberry enamel disc, rose-silver chrome lettering with deep plum outline.

### [iPhone](iphone.png)

Use case: style-transfer, color variants of one graphic asset. Input image is the finished transparent Digamma logo used by a phone game app. Make a precise color-only edit of this file. Preserve exact composition and scale of the circular F, concentric rims and highlights, the uppercase title "DIGAMMA" (D I G A M M A) in exactly this typeface, all gaps and margins. Keep the silhouetted palms inside the badge. Keep the true transparent alpha background, negative space, and letter counters. Never add other text, new objects, background, scenery, a backing plate, or a frame. Keep crisp, high contrast polished edges ready for use on both light and dark phone backgrounds. Recolor this badge and lettering as follows. Polished white and silver chrome over graphite. A saturated iOS azure-blue #0074ed anodized F and bright ice-blue highlights against a midnight blue enamel circle, fine royal-blue outline to the silver title, crisp and restrained. All colors are in the silver-blue family.

### [Liquid Glass](glass.png)

Use case: style-transfer, color variants of one graphic asset. Input image is the finished transparent Digamma logo used by a phone game app. Make a precise color-only edit of this file. Preserve exact composition and scale of the circular F, concentric rims and highlights, the uppercase title "DIGAMMA" (D I G A M M A) in exactly this typeface, all gaps and margins. Keep the silhouetted palms inside the badge. Keep the true transparent alpha background, negative space, and letter counters. Never add other text, new objects, background, scenery, a backing plate, or a frame. Keep crisp, high contrast polished edges ready for use on both light and dark phone backgrounds. Recolor this badge and lettering as follows. Translucent blown blue glass. Luminous turquoise, aqua caustics and icy lavender #c9c0ff accents refracted in a polished crystal F, against a deep marine-blue glass circle. Chrome silver/cyan DIGAMMA lettering edged in sapphire. Dark sapphire tones at the base of the glass.

### [Golden Hour](golden.png)

Use case: style-transfer, color variants of one graphic asset. Input image is the finished transparent Digamma logo used by a phone game app. Make a precise color-only edit of this file. Preserve exact composition and scale of the circular F, concentric rims and highlights, the uppercase title "DIGAMMA" (D I G A M M A) in exactly this typeface, all gaps and margins. Keep the silhouetted palms inside the badge. Keep the true transparent alpha background, negative space, and letter counters. Never add other text, new objects, background, scenery, a backing plate, or a frame. Keep crisp, high contrast polished edges ready for use on both light and dark phone backgrounds. Recolor this badge and lettering as follows. Warm sunlit golden-hour. Retain the sunset in the F, shift toward glowing champagne, warm orange, cream, amber and apricot #ffbf72 glints. Plum inner disc. Warm silver gold chrome title with aubergine edging.

## Music and video artwork

The original Sixify and Netsix palm icons are the Vice Pink variants in `icons/spotify` and `icons/plex`. The other seven variants of each were made with ImageGen using the originals and the corresponding Digamma menu palettes. The icon importer keeps the discs at the same size, removes exterior padding and prepares the native textures. The splash renderer uses the actual PC menu backgrounds and adds app-specific lettering, a waveform for Sixify and a filmstrip for Netsix.

To refresh prepared assets after changing the artwork, run these commands from `paired` with the sibling Digamma PC source tree and its LLVM-MinGW tools. Normal builds use the prepared assets.

```powershell
.\artwork\icons.ps1 -App digamma -DigammaHeader ..\..\Digamma\pc\icon_tiles.h
.\artwork\icons.ps1 -App spotify
.\artwork\icons.ps1 -App plex
.\artwork\render-media.ps1
```
