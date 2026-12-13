use rustvel::prelude::*;

/// A live component: its actions run on the server and the page updates without a reload.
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
            "add" => {
                let item = self.draft.trim().to_string();
                if !item.is_empty() {
                    self.items.push(item);
                }
                self.draft.clear();
            }
            "remove" => {
                let index = args.as_u64().unwrap_or(0) as usize;
                if index < self.items.len() {
                    self.items.remove(index);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The browser may only type into `draft`.
    fn bindable() -> &'static [&'static str] {
        &["draft"]
    }
}
