#[cfg(target_os = "ios")]
#[path = "../src/ios/text_input.rs"]
mod text_input;

// Native protocol construction does not need a GPUI window, renderer, or a
// second text model. This fixture deliberately has no registered input handler.
#[cfg(target_os = "ios")]
mod window {
    use gpui::{PlatformInput, PlatformInputHandler};
    use std::{
        cell::{Cell, RefCell},
        rc::Weak,
    };

    thread_local! {
        static HANDLER_QUERIES: Cell<usize> = const { Cell::new(0) };
        static INPUT_HANDLER: RefCell<Option<PlatformInputHandler>> = const { RefCell::new(None) };
        static INPUT_EVENTS: RefCell<Vec<PlatformInput>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn handler_queries() -> usize {
        HANDLER_QUERIES.with(Cell::get)
    }

    pub(crate) fn set_input_handler(handler: Option<PlatformInputHandler>) {
        HANDLER_QUERIES.with(|queries| queries.set(0));
        INPUT_HANDLER.with(|slot| *slot.borrow_mut() = handler);
        INPUT_EVENTS.with(|events| events.borrow_mut().clear());
    }

    pub(crate) fn take_input_events() -> Vec<PlatformInput> {
        INPUT_EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
    }

    pub(crate) struct IosWindowState;

    impl IosWindowState {
        pub(crate) fn with_input_handler<R>(
            &self,
            callback: impl FnOnce(&mut PlatformInputHandler) -> R,
        ) -> Option<R> {
            let mut handler = INPUT_HANDLER.with(|slot| slot.borrow_mut().take())?;
            let result = callback(&mut handler);
            INPUT_HANDLER.with(|slot| *slot.borrow_mut() = Some(handler));
            Some(result)
        }

        pub(crate) fn dispatch_input(&self, input: PlatformInput) {
            INPUT_EVENTS.with(|events| events.borrow_mut().push(input));
        }
    }

    #[derive(Default)]
    pub(crate) struct WindowReference(pub(crate) RefCell<Weak<IosWindowState>>);

    impl WindowReference {
        pub(crate) fn with_window<R>(
            &self,
            callback: impl FnOnce(&IosWindowState) -> R,
        ) -> Option<R> {
            HANDLER_QUERIES.with(|queries| queries.set(queries.get() + 1));
            self.0.borrow().upgrade().map(|window| callback(&window))
        }
    }
}

#[cfg(target_os = "ios")]
mod delete_backward_tests {
    use super::{text_input, window};
    use gpui::{
        AnyWindowHandle, AppContext as _, Bounds, Context, ElementInputHandler, EntityInputHandler,
        FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, Modifiers,
        ParentElement as _, Pixels, PlatformInput, PlatformWindow as _, Point, Render, Styled as _,
        TestAppContext, UTF16Selection, Window, canvas, div,
    };
    use objc2::MainThreadMarker;
    use objc2_core_foundation::CGRect;
    use objc2_ui_kit::UIKeyInput;
    use std::{ops::Range, rc::Rc};

    struct DocumentView {
        focus_handle: FocusHandle,
        text: String,
        selection: Range<usize>,
        replacements: Vec<(Option<Range<usize>>, String)>,
    }

    impl DocumentView {
        fn set_state(&mut self, text: &str, selection: Range<usize>) {
            self.text = text.to_string();
            self.selection = selection;
            self.replacements.clear();
        }
    }

    impl Render for DocumentView {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let view = cx.entity();
            let focus_handle = self.focus_handle.clone();
            div().size_full().track_focus(&self.focus_handle).child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        window.handle_input(
                            &focus_handle,
                            ElementInputHandler::new(bounds, view),
                            cx,
                        );
                    },
                )
                .size_full(),
            )
        }
    }

    impl EntityInputHandler for DocumentView {
        fn text_for_range(
            &mut self,
            range: Range<usize>,
            _adjusted_range: &mut Option<Range<usize>>,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Option<String> {
            self.text.get(range).map(str::to_owned)
        }

        fn selected_text_range(
            &mut self,
            _ignore_disabled_input: bool,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Option<UTF16Selection> {
            Some(UTF16Selection {
                range: self.selection.clone(),
                reversed: false,
            })
        }

        fn marked_text_range(
            &self,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Option<Range<usize>> {
            None
        }

        fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

        fn replace_text_in_range(
            &mut self,
            range: Option<Range<usize>>,
            text: &str,
            _window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let range = range.unwrap_or_else(|| self.selection.clone());
            self.text.replace_range(range.clone(), text);
            self.selection = range.start + text.len()..range.start + text.len();
            self.replacements.push((Some(range), text.to_string()));
            cx.notify();
        }

        fn replace_and_mark_text_in_range(
            &mut self,
            range: Option<Range<usize>>,
            text: &str,
            _new_selected_range: Option<Range<usize>>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            self.replace_text_in_range(range, text, window, cx);
        }

        fn bounds_for_range(
            &mut self,
            _range: Range<usize>,
            element_bounds: Bounds<Pixels>,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Option<Bounds<Pixels>> {
            Some(element_bounds)
        }

        fn character_index_for_point(
            &mut self,
            _point: Point<Pixels>,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Option<usize> {
            None
        }

        fn text_length_utf16(
            &mut self,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Option<usize> {
            Some(self.text.len())
        }
    }

    pub(crate) fn delete_backward_at_start_dispatches_backspace(main_thread: MainThreadMarker) {
        let mut cx = TestAppContext::single();
        let window_handle = cx.add_window(|window, cx| {
            let focus_handle = cx.focus_handle();
            focus_handle.focus(window, cx);
            DocumentView {
                focus_handle,
                text: "milk".to_string(),
                selection: 0..0,
                replacements: Vec::new(),
            }
        });
        let view = window_handle.root(&mut cx).expect("window has a root view");
        let window_handle = AnyWindowHandle::from(window_handle);
        cx.update_window(window_handle, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();

        let mut platform_window = cx
            .platform()
            .window(window_handle)
            .expect("test window exists");
        let handler = platform_window
            .take_input_handler()
            .expect("focused view installed an input handler");
        window::set_input_handler(Some(handler));

        let window_state = Rc::new(window::IosWindowState);
        let native_view = text_input::TextInputView::new(CGRect::ZERO, main_thread);
        native_view.set_window(Rc::downgrade(&window_state));

        let assert_backspace_event = || {
            let events = window::take_input_events();
            match events.as_slice() {
                [
                    PlatformInput::KeyDown(KeyDownEvent {
                        keystroke,
                        is_held,
                        prefer_character_input,
                    }),
                ] => {
                    assert_eq!(keystroke.key, "backspace");
                    assert_eq!(keystroke.modifiers, Modifiers::default());
                    assert_eq!(keystroke.key_char, None);
                    assert!(!is_held);
                    assert!(!prefer_character_input);
                }
                other => panic!("expected one backspace key down, got {other:?}"),
            }
        };

        // At the start of non-empty text there is nothing to delete, so the app hears backspace.
        UIKeyInput::deleteBackward(&*native_view);
        assert_eq!(view.read_with(&cx, |view, _| view.text.clone()), "milk");
        assert!(view.read_with(&cx, |view, _| view.replacements.is_empty()));
        assert_backspace_event();

        // The same holds for an empty document.
        view.update(&mut cx, |view, cx| {
            view.set_state("", 0..0);
            cx.notify();
        });
        UIKeyInput::deleteBackward(&*native_view);
        assert_eq!(view.read_with(&cx, |view, _| view.text.clone()), "");
        assert!(view.read_with(&cx, |view, _| view.replacements.is_empty()));
        assert_backspace_event();

        // With a character before the caret the edit is sent instead.
        view.update(&mut cx, |view, cx| {
            view.set_state("milk", 4..4);
            cx.notify();
        });
        UIKeyInput::deleteBackward(&*native_view);
        assert_eq!(view.read_with(&cx, |view, _| view.text.clone()), "mil");
        assert_eq!(
            view.read_with(&cx, |view, _| view.replacements.clone()),
            vec![(Some(3..4), String::new())]
        );
        assert!(window::take_input_events().is_empty());

        // A non-empty selection is deleted without a synthetic key press too.
        view.update(&mut cx, |view, cx| {
            view.set_state("milk", 1..3);
            cx.notify();
        });
        UIKeyInput::deleteBackward(&*native_view);
        assert_eq!(view.read_with(&cx, |view, _| view.text.clone()), "mk");
        assert_eq!(
            view.read_with(&cx, |view, _| view.replacements.clone()),
            vec![(Some(1..3), String::new())]
        );
        assert!(window::take_input_events().is_empty());

        window::set_input_handler(None);
        drop(platform_window);
        cx.quit();
        cx.run_until_parked();
    }
}

fn main() {
    #[cfg(target_os = "ios")]
    {
        let main_thread = objc2::MainThreadMarker::new().expect("native test runs on main thread");
        text_input::tests::native_protocol_smoke_test(main_thread);
        text_input::tests::stale_objects_do_not_route_to_handler(
            main_thread,
            window::handler_queries,
        );
        delete_backward_tests::delete_backward_at_start_dispatches_backspace(main_thread);
        println!("UIKit text input native protocol smoke test passed");
    }
}
