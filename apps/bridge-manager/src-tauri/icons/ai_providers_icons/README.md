# Provider artwork

Root SVGs are the existing owner-supplied color assets, retained unchanged. Models displays them on compact, centered tiles: dark grey in the dark theme and white in the light theme.

`white/` and `black/` contain monochrome derivatives for the main provider selector and its options: white on dark surfaces, black on light surfaces, without added backgrounds or outlines. Z.ai uses the lettermark without the original app-icon tile. Gemini uses the original mask silhouette. Qwen's original SVG embeds a PNG; its monochrome versions trace the colored emblem into vector contours and omit the white backdrop.

The local server uses the owner-supplied Lucide Router SVG inline, inheriting the surrounding monochrome color. Unknown custom providers use a neutral server symbol.

After editing artwork, run `node scripts/generate-provider-logos.mjs` from the repository root to refresh the self-contained UI bundle data. No runtime network or filesystem lookup is needed.
