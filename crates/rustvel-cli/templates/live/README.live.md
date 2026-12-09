## Live components

Parts of this app's pages update without reloading, written in Rust only: see `src/live/todo_list.rs` and its view
`views/live/todo-list.html`. Put one on any page with `{{ live("todo-list") }}`; make more with
`rustvel make:live Counter`.
