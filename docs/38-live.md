# Live components

Interactive parts of a page written in Rust only: actions run on the server and the page updates
without a reload. New apps load `public/js/rustvel-live.js` in their layout; `rustvel new app --live` also puts an
example on the dashboard.

```rust
#[derive(Default, Serialize, Deserialize)]
pub struct TodoList {
    pub items: Vec<String>,
    pub draft: String,
}

impl live::Component for TodoList {
    const NAME: &'static str = "todo-list";
    const VIEW: &'static str = "live/todo-list";

    async fn action(&mut self, name: &str, args: Value) -> Result<()> {
        match name {
            "add" => self.items.push(std::mem::take(&mut self.draft)),
            "remove" => {
                self.items.remove(args.as_u64().unwrap_or(0) as usize);
            }
            _ => {}
        }
        Ok(())
    }

    /// What the browser may set with live:model. Everything else only changes through actions.
    fn bindable() -> &'static [&'static str] {
        &["draft"]
    }
}

// at boot
live::register::<TodoList>();
```

```html
<!-- views/live/todo-list.html -->
<form live:submit="add"><input live:model="draft" value="{{ draft }}"><button>Add</button></form>
<ul>{% for item in items %}<li>{{ item }} <button live:click="remove({{ loop.index0 }})">x</button></li>{% endfor %}</ul>

<!-- any page -->
{{ live("todo-list", {"items": ["milk"]}) }}
```

| In the view | Does |
|---|---|
| `live:click="save"`, `live:click="remove(3)"` | runs the action, with arguments |
| `live:submit="save"` | on a form, runs the action instead of posting |
| `live:model="title"` | sends the input's value with the next action |
| `live:model.instant="search"` | sends it as you type |

The component's state travels with the page, signed with the app key: it can't be edited in the browser.
`mount()` runs once when it first appears. `rustvel make:live Counter` writes one.
