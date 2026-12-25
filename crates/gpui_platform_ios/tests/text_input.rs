#[cfg(target_os = "ios")]
#[path = "../src/ios/text_input.rs"]
mod text_input;

// Native protocol construction does not need a GPUI window, renderer, or a
// second text model. Tests that drive a real input handler fill `INPUT_HANDLER`.
#[cfg(target_os = "ios")]
mod window {
    use gpui::PlatformInputHandler;
    use std::{
        cell::{Cell, RefCell},
        rc::Weak,
    };

    thread_local! {
        static HANDLER_QUERIES: Cell<usize> = const { Cell::new(0) };
        static INPUT_HANDLER: RefCell<Option<PlatformInputHandler>> = const { RefCell::new(None) };
    }

    pub(crate) fn handler_queries() -> usize {
        HANDLER_QUERIES.with(Cell::get)
    }

    pub(crate) fn set_input_handler(handler: Option<PlatformInputHandler>) {
        INPUT_HANDLER.with(|slot| *slot.borrow_mut() = handler);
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
mod focus_edit_tests {
    use super::{text_input, window};
    use gpui::{
        AnyWindowHandle, AppContext as _, Bounds, Context, ElementInputHandler, Entity,
        EntityInputHandler, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
        Pixels, PlatformWindow as _, Point, Render, Styled as _, TestAppContext, UTF16Selection,
        Window, canvas, div,
    };
    use objc2::MainThreadMarker;
    use objc2_core_foundation::CGRect;
    use objc2_foundation::{NSRange, NSString};
    use objc2_ui_kit::{UIKeyInput, UITextInput};
    use std::{ops::Range, rc::Rc};

    #[derive(Clone, Debug, PartialEq)]
    struct DocumentSnapshot {
        text: String,
        selection: Range<usize>,
        marked: Option<Range<usize>>,
        replacements: Vec<(Option<Range<usize>>, String)>,
        marks: Vec<(String, Option<Range<usize>>)>,
        unmarks: usize,
    }

    struct DocumentView {
        focus_handle: FocusHandle,
        text: String,
        selection: Range<usize>,
        marked: Option<Range<usize>>,
        replacements: Vec<(Option<Range<usize>>, String)>,
        marks: Vec<(String, Option<Range<usize>>)>,
        unmarks: usize,
        accepts_input: bool,
    }

    impl DocumentView {
        fn new(focus_handle: FocusHandle, text: &str, selection: Range<usize>) -> Self {
            Self {
                focus_handle,
                text: text.to_string(),
                selection,
                marked: None,
                replacements: Vec::new(),
                marks: Vec::new(),
                unmarks: 0,
                accepts_input: true,
            }
        }

        fn snapshot(&self) -> DocumentSnapshot {
            DocumentSnapshot {
                text: self.text.clone(),
                selection: self.selection.clone(),
                marked: self.marked.clone(),
                replacements: self.replacements.clone(),
                marks: self.marks.clone(),
                unmarks: self.unmarks,
            }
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
            self.marked.clone()
        }

        fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
            self.unmarks += 1;
            self.marked = None;
        }

        fn replace_text_in_range(
            &mut self,
            range: Option<Range<usize>>,
            text: &str,
            _window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let recorded_range = range.clone();
            let range = range.unwrap_or_else(|| self.selection.clone());
            self.text.replace_range(range.clone(), text);
            self.selection = range.start + text.len()..range.start + text.len();
            self.marked = None;
            self.replacements.push((recorded_range, text.to_string()));
            cx.notify();
        }

        fn replace_and_mark_text_in_range(
            &mut self,
            range: Option<Range<usize>>,
            text: &str,
            new_selected_range: Option<Range<usize>>,
            _window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let range = range
                .or_else(|| self.marked.clone())
                .unwrap_or_else(|| self.selection.clone());
            self.text.replace_range(range.clone(), text);
            let marked = range.start..range.start + text.len();
            self.marked = Some(marked.clone());
            self.selection = new_selected_range
                .clone()
                .map(|selected| {
                    range.start + selected.start.min(text.len())
                        ..range.start + selected.end.min(text.len())
                })
                .unwrap_or_else(|| marked.clone());
            self.marks.push((text.to_string(), new_selected_range));
            cx.notify();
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

        fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
            self.accepts_input
        }
    }

    struct Form {
        fields: Vec<Entity<DocumentView>>,
    }

    impl Render for Form {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let mut form = div().size_full();
            for field in &self.fields {
                form = form.child(field.clone());
            }
            form
        }
    }

    fn create_form(
        cx: &mut TestAppContext,
        specs: Vec<(&str, Range<usize>)>,
    ) -> (AnyWindowHandle, Vec<Entity<DocumentView>>, Vec<FocusHandle>) {
        let window = cx.add_window(move |window, cx| {
            let mut fields = Vec::with_capacity(specs.len());
            for (index, (text, selection)) in specs.into_iter().enumerate() {
                let focus_handle = cx.focus_handle();
                if index == 0 {
                    focus_handle.focus(window, cx);
                }
                let field = cx.new(|_| DocumentView::new(focus_handle, text, selection));
                fields.push(field);
            }
            Form { fields }
        });
        let root = window.root(cx).expect("window has a root view");
        let fields = root.read_with(cx, |root, _| root.fields.clone());
        let focus_handles = fields
            .iter()
            .map(|field| field.read_with(cx, |field, _| field.focus_handle.clone()))
            .collect();
        (AnyWindowHandle::from(window), fields, focus_handles)
    }

    fn draw(cx: &mut TestAppContext, window_handle: AnyWindowHandle) {
        cx.update_window(window_handle, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .expect("window is open");
    }

    fn install_input_handler(
        cx: &mut TestAppContext,
        window_handle: AnyWindowHandle,
        native_view: &text_input::TextInputView,
    ) {
        let mut platform_window = cx
            .platform()
            .window(window_handle)
            .expect("test window exists");
        let handler = platform_window
            .take_input_handler()
            .expect("focused field installed an input handler");
        // Mirrors IosWindow::set_input_handler, which updates the native field
        // identity before storing the replacement adapter.
        native_view.set_input_field(handler.focus_id());
        window::set_input_handler(Some(handler));
    }

    fn snapshot(cx: &TestAppContext, field: &Entity<DocumentView>) -> DocumentSnapshot {
        field.read_with(cx, |field, _| field.snapshot())
    }

    fn focus(cx: &mut TestAppContext, window_handle: AnyWindowHandle, handle: &FocusHandle) {
        cx.update_window(window_handle, |_, window, cx| {
            handle.focus(window, cx);
        })
        .expect("window is open");
    }

    fn reconcile(native_view: &text_input::TextInputView) {
        objc2::rc::autoreleasepool(|_| native_view.reconcile_for_test());
    }

    fn finish(cx: &mut TestAppContext) {
        window::set_input_handler(None);
        cx.quit();
        cx.run_until_parked();
    }

    pub(crate) fn deferred_edits_replay_onto_newly_focused_field(main_thread: MainThreadMarker) {
        let mut cx = TestAppContext::single();
        let (window_handle, fields, focus_handles) =
            create_form(&mut cx, vec![("user", 4..4), ("", 0..0)]);
        let first = fields[0].clone();
        let second = fields[1].clone();
        draw(&mut cx, window_handle);

        let native_view = text_input::TextInputView::new(CGRect::ZERO, main_thread);
        let window_state = Rc::new(window::IosWindowState);
        native_view.set_window(Rc::downgrade(&window_state));
        install_input_handler(&mut cx, window_handle, &native_view);

        // Focus moves to the second field before the next frame installs its
        // handler, so native input still arrives through the first field's
        // adapter.
        focus(&mut cx, window_handle, &focus_handles[1]);

        UIKeyInput::insertText(&*native_view, &NSString::from_str("ex"));
        UIKeyInput::insertText(&*native_view, &NSString::from_str("am"));
        UIKeyInput::deleteBackward(&*native_view);
        native_view
            .setMarkedText_selectedRange(Some(&NSString::from_str("ple")), NSRange::new(3, 0));
        native_view.unmarkText();
        UIKeyInput::insertText(&*native_view, &NSString::from_str("s"));
        assert_eq!(native_view.pending_edit_count_for_test(), 6);
        assert_eq!(snapshot(&cx, &first).text, "user");
        assert_eq!(snapshot(&cx, &second).text, "");

        // A keyboard reconciliation can run before the next draw. It must keep
        // the deferred edits queued for the field that is actually focused.
        reconcile(&native_view);
        assert_eq!(native_view.pending_edit_count_for_test(), 6);
        assert_eq!(snapshot(&cx, &first).text, "user");
        assert_eq!(snapshot(&cx, &second).text, "");

        draw(&mut cx, window_handle);
        install_input_handler(&mut cx, window_handle, &native_view);
        assert_eq!(native_view.pending_edit_count_for_test(), 6);
        assert_eq!(snapshot(&cx, &second).text, "");

        reconcile(&native_view);
        assert_eq!(native_view.pending_edit_count_for_test(), 0);
        assert_eq!(
            snapshot(&cx, &first),
            DocumentSnapshot {
                text: "user".to_string(),
                selection: 4..4,
                marked: None,
                replacements: Vec::new(),
                marks: Vec::new(),
                unmarks: 0,
            }
        );
        assert_eq!(
            snapshot(&cx, &second),
            DocumentSnapshot {
                text: "exaples".to_string(),
                selection: 7..7,
                marked: None,
                replacements: vec![
                    (None, "ex".to_string()),
                    (None, "am".to_string()),
                    (Some(3..4), String::new()),
                    (None, "s".to_string()),
                ],
                marks: vec![("ple".to_string(), Some(3..3))],
                unmarks: 1,
            }
        );

        // The new handler now edits directly without deferring.
        UIKeyInput::insertText(&*native_view, &NSString::from_str("!"));
        assert_eq!(native_view.pending_edit_count_for_test(), 0);
        assert_eq!(snapshot(&cx, &second).text, "exaples!");
        assert_eq!(snapshot(&cx, &first).text, "user");
        finish(&mut cx);
    }

    pub(crate) fn deferred_edits_stay_ordered_around_later_native_edits(
        main_thread: MainThreadMarker,
    ) {
        let mut cx = TestAppContext::single();
        let (window_handle, fields, focus_handles) =
            create_form(&mut cx, vec![("", 0..0), ("", 0..0)]);
        let first = fields[0].clone();
        let second = fields[1].clone();
        draw(&mut cx, window_handle);

        let native_view = text_input::TextInputView::new(CGRect::ZERO, main_thread);
        let window_state = Rc::new(window::IosWindowState);
        native_view.set_window(Rc::downgrade(&window_state));
        install_input_handler(&mut cx, window_handle, &native_view);

        focus(&mut cx, window_handle, &focus_handles[1]);
        UIKeyInput::insertText(&*native_view, &NSString::from_str("ab"));
        assert_eq!(native_view.pending_edit_count_for_test(), 1);

        draw(&mut cx, window_handle);
        install_input_handler(&mut cx, window_handle, &native_view);

        // The new field's handler is installed, but UIKit has not reconciled
        // yet. A newer edit must not overtake the earlier queued edit.
        UIKeyInput::insertText(&*native_view, &NSString::from_str("c"));
        assert_eq!(native_view.pending_edit_count_for_test(), 0);
        assert_eq!(snapshot(&cx, &second).text, "abc");
        assert_eq!(snapshot(&cx, &second).selection, 3..3);
        assert_eq!(
            snapshot(&cx, &second).replacements,
            vec![(None, "ab".to_string()), (None, "c".to_string()),]
        );
        assert_eq!(snapshot(&cx, &first).text, "");

        reconcile(&native_view);
        assert_eq!(snapshot(&cx, &second).text, "abc");
        assert_eq!(native_view.pending_edit_count_for_test(), 0);
        finish(&mut cx);
    }

    pub(crate) fn deferred_edits_are_dropped_when_focus_moves_again_or_is_lost(
        main_thread: MainThreadMarker,
    ) {
        let mut cx = TestAppContext::single();
        let (window_handle, fields, focus_handles) =
            create_form(&mut cx, vec![("user", 4..4), ("", 0..0), ("", 0..0)]);
        let first = fields[0].clone();
        let second = fields[1].clone();
        let third = fields[2].clone();
        draw(&mut cx, window_handle);

        let native_view = text_input::TextInputView::new(CGRect::ZERO, main_thread);
        let window_state = Rc::new(window::IosWindowState);
        native_view.set_window(Rc::downgrade(&window_state));
        install_input_handler(&mut cx, window_handle, &native_view);

        focus(&mut cx, window_handle, &focus_handles[1]);
        UIKeyInput::insertText(&*native_view, &NSString::from_str("lost"));
        assert_eq!(native_view.pending_edit_count_for_test(), 1);

        // Focus moves past the deferred field before the next frame.
        focus(&mut cx, window_handle, &focus_handles[2]);
        reconcile(&native_view);
        assert_eq!(native_view.pending_edit_count_for_test(), 0);
        assert_eq!(snapshot(&cx, &first).text, "user");
        assert_eq!(snapshot(&cx, &second).text, "");
        assert_eq!(snapshot(&cx, &third).text, "");

        // Input for the newly focused third field is still delivered once its
        // handler is installed.
        UIKeyInput::insertText(&*native_view, &NSString::from_str("kept"));
        assert_eq!(native_view.pending_edit_count_for_test(), 1);
        draw(&mut cx, window_handle);
        install_input_handler(&mut cx, window_handle, &native_view);
        reconcile(&native_view);
        assert_eq!(native_view.pending_edit_count_for_test(), 0);
        assert_eq!(snapshot(&cx, &third).text, "kept");
        assert_eq!(snapshot(&cx, &first).text, "user");
        assert_eq!(snapshot(&cx, &second).text, "");

        // Losing focus discards edits queued for a field that is no longer active.
        focus(&mut cx, window_handle, &focus_handles[1]);
        UIKeyInput::insertText(&*native_view, &NSString::from_str("dropped"));
        assert_eq!(native_view.pending_edit_count_for_test(), 1);
        native_view.state_changed(gpui::TextInputStateChange::FocusLost);
        assert_eq!(native_view.pending_edit_count_for_test(), 0);
        assert_eq!(snapshot(&cx, &second).text, "");
        finish(&mut cx);
    }

    pub(crate) fn deferred_edits_are_dropped_when_target_refuses_input(
        main_thread: MainThreadMarker,
    ) {
        let mut cx = TestAppContext::single();
        let (window_handle, fields, focus_handles) =
            create_form(&mut cx, vec![("user", 4..4), ("", 0..0)]);
        let first = fields[0].clone();
        let second = fields[1].clone();
        draw(&mut cx, window_handle);

        let native_view = text_input::TextInputView::new(CGRect::ZERO, main_thread);
        let window_state = Rc::new(window::IosWindowState);
        native_view.set_window(Rc::downgrade(&window_state));
        install_input_handler(&mut cx, window_handle, &native_view);

        // Input to a focused field that refuses text does not queue.
        first.update(&mut cx, |field, _| field.accepts_input = false);
        UIKeyInput::insertText(&*native_view, &NSString::from_str("x"));
        assert_eq!(native_view.pending_edit_count_for_test(), 0);
        assert_eq!(snapshot(&cx, &first).text, "user");
        first.update(&mut cx, |field, _| field.accepts_input = true);

        // Input deferred for a newly focused field is discarded during replay
        // if that field refuses text instead of staying queued forever.
        second.update(&mut cx, |field, _| field.accepts_input = false);
        focus(&mut cx, window_handle, &focus_handles[1]);
        UIKeyInput::insertText(&*native_view, &NSString::from_str("y"));
        assert_eq!(native_view.pending_edit_count_for_test(), 1);
        draw(&mut cx, window_handle);
        install_input_handler(&mut cx, window_handle, &native_view);
        reconcile(&native_view);
        assert_eq!(native_view.pending_edit_count_for_test(), 0);
        assert_eq!(snapshot(&cx, &first).text, "user");
        assert_eq!(snapshot(&cx, &second).text, "");
        finish(&mut cx);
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
        focus_edit_tests::deferred_edits_replay_onto_newly_focused_field(main_thread);
        focus_edit_tests::deferred_edits_stay_ordered_around_later_native_edits(main_thread);
        focus_edit_tests::deferred_edits_are_dropped_when_focus_moves_again_or_is_lost(main_thread);
        focus_edit_tests::deferred_edits_are_dropped_when_target_refuses_input(main_thread);
        println!("UIKit text input native protocol smoke test passed");
    }
}
