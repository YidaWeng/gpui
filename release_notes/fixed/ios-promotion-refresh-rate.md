gpui_platform_ios: Run the display link at the screen's maximum refresh rate.
On 120 Hz iPhones, apps that add `CADisableMinimumFrameDurationOnPhone` to
their Info.plist can now render at up to 120 frames per second instead of
staying at 60.
