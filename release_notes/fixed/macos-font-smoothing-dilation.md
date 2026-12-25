gpui_platform_apple: Disable font smoothing when rasterizing glyphs with zero
dilation. Dark text and text rendered when `AppleFontSmoothing` is disabled no
longer come out slightly thickened on macOS.
