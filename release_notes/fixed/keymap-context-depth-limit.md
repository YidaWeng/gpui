gpui: `KeyContext::parse` and `KeyBindingContextPredicate::parse` no longer
overflow the stack on deeply nested input. Predicates nested beyond 128 levels
now return an error instead of aborting the process.
