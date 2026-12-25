//! Option-key side reporting and per-window OptionAsAlt policies.
use super::{
    driver,
    ime::{self, Edit},
    input_window, test,
};
use futures::{StreamExt, channel::mpsc};
use gpui::{
    AsyncApp, FocusHandle, KeyDownEvent, Modifiers, OptionAsAlt, OptionKeySide, Render,
    WindowHandle, div, prelude::*,
};
use objc2_app_kit::NSEventModifierFlags;

const KEY_B: u16 = 0x0b;
const KEY_J: u16 = 0x26;
const KEY_X: u16 = 0x07;

fn left_option() -> NSEventModifierFlags {
    NSEventModifierFlags(0x0000_0020) | NSEventModifierFlags::Option
}

fn right_option() -> NSEventModifierFlags {
    NSEventModifierFlags(0x0000_0040) | NSEventModifierFlags::Option
}

#[derive(Debug, PartialEq)]
struct KeyRecord {
    key: String,
    key_char: Option<String>,
    modifiers: Modifiers,
    option_key_side: Option<OptionKeySide>,
    prefer_character_input: bool,
    is_held: bool,
}

struct OptionProbe {
    focus: FocusHandle,
    events: mpsc::UnboundedSender<KeyRecord>,
}

impl Render for OptionProbe {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let _ = this.events.unbounded_send(KeyRecord {
                    key: event.keystroke.key.clone(),
                    key_char: event.keystroke.key_char.clone(),
                    modifiers: event.keystroke.modifiers,
                    option_key_side: event.option_key_side,
                    prefer_character_input: event.prefer_character_input,
                    is_held: event.is_held,
                });
                cx.stop_propagation();
            }))
    }
}

async fn option_probe(
    cx: &mut AsyncApp,
) -> (
    WindowHandle<OptionProbe>,
    mpsc::UnboundedReceiver<KeyRecord>,
) {
    let (events, received) = mpsc::unbounded();
    let handle = input_window(cx, move |focus| OptionProbe { focus, events }).await;
    (handle, received)
}

#[test]
async fn option_key_side_is_reported_for_native_keydowns(cx: &mut AsyncApp) {
    let (handle, mut events) = option_probe(cx).await;

    driver::press_key(handle, cx, NSEventModifierFlags::empty(), "b", "b", KEY_B).await;
    let plain = events.next().await.unwrap();
    assert_eq!(plain.option_key_side, None);
    assert!(!plain.modifiers.alt);
    assert_eq!(plain.key, "b");

    driver::press_key(handle, cx, left_option(), "∫", "b", KEY_B).await;
    let left = events.next().await.unwrap();
    assert_eq!(left.option_key_side, Some(OptionKeySide::Left));
    assert!(left.modifiers.alt);
    assert!(!left.prefer_character_input);

    driver::press_key(handle, cx, right_option(), "∫", "b", KEY_B).await;
    let right = events.next().await.unwrap();
    assert_eq!(right.option_key_side, Some(OptionKeySide::Right));
    assert!(right.modifiers.alt);

    driver::press_key(handle, cx, left_option() | right_option(), "∫", "b", KEY_B).await;
    let both = events.next().await.unwrap();
    assert_eq!(both.option_key_side, None);
    assert!(both.modifiers.alt);
}

#[test]
async fn option_key_side_survives_do_command_by_selector(cx: &mut AsyncApp) {
    let (handle, mut events) = option_probe(cx).await;
    // Right arrow has no character, so it goes through the input context and
    // comes back through `doCommandBySelector:`.
    driver::press_key(handle, cx, left_option(), "\u{f703}", "\u{f703}", 0x7c).await;
    let event = events.next().await.unwrap();
    assert_eq!(event.key, "right");
    assert_eq!(event.option_key_side, Some(OptionKeySide::Left));
    assert!(event.modifiers.alt);
    assert!(!event.is_held);
    assert!(!event.prefer_character_input);
}

#[test]
async fn option_as_alt_policy_rewrites_only_matching_option_keys(cx: &mut AsyncApp) {
    let (handle, mut events) = option_probe(cx).await;
    assert_eq!(
        handle
            .update(cx, |_, window, _| window.option_as_alt())
            .unwrap(),
        OptionAsAlt::None
    );

    driver::press_key(handle, cx, NSEventModifierFlags::empty(), "b", "b", KEY_B).await;
    let baseline = events.next().await.unwrap();

    driver::press_key(handle, cx, left_option(), "∫", "b", KEY_B).await;
    let composed = events.next().await.unwrap();
    assert_eq!(composed.option_key_side, Some(OptionKeySide::Left));
    assert!(composed.modifiers.alt);
    assert_eq!(composed.key, baseline.key);

    handle
        .update(cx, |_, window, _| {
            window.set_option_as_alt(OptionAsAlt::OnlyLeft)
        })
        .unwrap();
    assert_eq!(
        handle
            .update(cx, |_, window, _| window.option_as_alt())
            .unwrap(),
        OptionAsAlt::OnlyLeft
    );

    driver::press_key(handle, cx, left_option(), "∫", "b", KEY_B).await;
    let rewritten = events.next().await.unwrap();
    assert_eq!(rewritten.key_char, baseline.key_char);
    assert_eq!(rewritten.key, baseline.key);
    assert_eq!(
        rewritten.modifiers,
        Modifiers {
            alt: true,
            ..baseline.modifiers
        }
    );
    assert_eq!(rewritten.option_key_side, Some(OptionKeySide::Left));
    assert!(!rewritten.prefer_character_input);

    driver::press_key(handle, cx, right_option(), "∫", "b", KEY_B).await;
    let unmatched_side = events.next().await.unwrap();
    assert_eq!(unmatched_side.key_char, composed.key_char);
    assert_eq!(unmatched_side.option_key_side, Some(OptionKeySide::Right));

    handle
        .update(cx, |_, window, _| {
            window.set_option_as_alt(OptionAsAlt::OnlyRight)
        })
        .unwrap();
    driver::press_key(handle, cx, right_option(), "∫", "b", KEY_B).await;
    let rewritten_right = events.next().await.unwrap();
    assert_eq!(rewritten_right.key_char, baseline.key_char);
    assert_eq!(rewritten_right.option_key_side, Some(OptionKeySide::Right));

    driver::press_key(handle, cx, left_option(), "∫", "b", KEY_B).await;
    let unmatched_left = events.next().await.unwrap();
    assert_eq!(unmatched_left.key_char, composed.key_char);
    assert_eq!(unmatched_left.option_key_side, Some(OptionKeySide::Left));

    handle
        .update(cx, |_, window, _| {
            window.set_option_as_alt(OptionAsAlt::Both)
        })
        .unwrap();
    for (modifiers, side) in [
        (left_option(), Some(OptionKeySide::Left)),
        (right_option(), Some(OptionKeySide::Right)),
        (left_option() | right_option(), None),
    ] {
        driver::press_key(handle, cx, modifiers, "∫", "b", KEY_B).await;
        let both = events.next().await.unwrap();
        assert_eq!(both.key_char, baseline.key_char, "modifiers: {modifiers:?}");
        assert_eq!(both.option_key_side, side, "modifiers: {modifiers:?}");
    }

    handle
        .update(cx, |_, window, _| {
            window.set_option_as_alt(OptionAsAlt::None)
        })
        .unwrap();
    assert_eq!(
        handle
            .update(cx, |_, window, _| window.option_as_alt())
            .unwrap(),
        OptionAsAlt::None
    );
}

#[test]
async fn option_as_alt_policy_bypasses_the_input_context_while_composing(cx: &mut AsyncApp) {
    let (handle, mut edits) = ime::field(cx).await;
    handle
        .update(cx, |_, window, _| {
            window.set_option_as_alt(OptionAsAlt::OnlyLeft)
        })
        .unwrap();
    driver::mark_acute_e(handle, cx).await;
    match edits.next().await.unwrap() {
        Edit::Mark {
            replacement: None,
            text,
            ..
        } => assert_eq!(text, "´"),
        edit => panic!("expected marked text, got {edit:?}"),
    }

    driver::press_key(handle, cx, left_option(), "∫", "b", KEY_B).await;
    assert!(
        edits.try_recv().is_err(),
        "a policy-matched Option key must bypass the input context while composing"
    );
}

#[test]
async fn option_as_alt_policy_keeps_matching_option_keys_from_composing(cx: &mut AsyncApp) {
    let (handle, mut edits) = ime::field(cx).await;

    // By default Option keeps composing through the input context.
    driver::press_key(handle, cx, left_option(), "∫", "b", KEY_B).await;
    assert_eq!(edits.next().await, Some(Edit::Commit(None, "∫".into())));

    // Only the left Option key becomes Alt; the right still composes.
    handle
        .update(cx, |_, window, _| {
            window.set_option_as_alt(OptionAsAlt::OnlyLeft)
        })
        .unwrap();
    driver::press_key(handle, cx, left_option(), "∫", "b", KEY_B).await;
    driver::press_key(handle, cx, right_option(), "∂", "j", KEY_J).await;
    assert_eq!(edits.next().await, Some(Edit::Commit(None, "∂".into())));

    // Only the right Option key becomes Alt; the left still composes.
    handle
        .update(cx, |_, window, _| {
            window.set_option_as_alt(OptionAsAlt::OnlyRight)
        })
        .unwrap();
    driver::press_key(handle, cx, right_option(), "∂", "j", KEY_J).await;
    driver::press_key(handle, cx, left_option(), "∫", "b", KEY_B).await;
    assert_eq!(edits.next().await, Some(Edit::Commit(None, "∫".into())));

    // Neither Option key composes; an unmodified key still reaches the text client.
    handle
        .update(cx, |_, window, _| {
            window.set_option_as_alt(OptionAsAlt::Both)
        })
        .unwrap();
    driver::press_key(handle, cx, left_option(), "∫", "b", KEY_B).await;
    driver::press_key(handle, cx, right_option(), "∂", "j", KEY_J).await;
    // Alt-key presses should run as key bindings, but if the policy ever skips
    // the input context while keeping the character, an auto-repeat would type it.
    driver::press_key_event(handle, cx, left_option(), "∫", "b", true, KEY_B).await;
    driver::press_key(handle, cx, NSEventModifierFlags::empty(), "x", "x", KEY_X).await;
    assert_eq!(edits.next().await, Some(Edit::Commit(None, "x".into())));
    assert!(edits.try_recv().is_err());
}
