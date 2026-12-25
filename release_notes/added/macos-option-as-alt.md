gpui_platform_macos: Distinguish the left and right Option keys. A window can
choose which Option key acts as Alt with `Window::set_option_as_alt`, and
`KeyDownEvent::option_key_side` reports which Option key was pressed.
