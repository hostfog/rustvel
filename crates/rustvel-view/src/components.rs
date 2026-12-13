//! Components, slots and stacks.
//!
//! `views/components/alert.html`:
//!
//! ```jinja
//! <div class="alert alert-{{ type }}" {{ attributes }}>
//!   {% if title %}<strong>{{ title }}</strong>{% endif %}
//!   {{ slot }}
//! </div>
//! ```
//!
//! Used as `<x-alert type="error"><x-slot:title>Oops</x-slot>Something broke.</x-alert>`. A component sees only
//! what it's given: its attributes, `slot`, named slots and `attributes` (every attribute, ready for a tag).

use std::cell::RefCell;
use std::collections::HashMap;

use minijinja::value::{Kwargs, Value};
use minijinja::{Error, ErrorKind, State};

thread_local! {
    static SLOTS: RefCell<Vec<HashMap<String, String>>> = const { RefCell::new(Vec::new()) };
    static STACKS: RefCell<HashMap<String, Vec<String>>> = RefCell::new(HashMap::new());
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(crate) fn component(state: &State, name: String, kwargs: Kwargs) -> Result<Value, Error> {
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) || name.contains("..") {
        return Err(Error::new(ErrorKind::InvalidOperation, format!("`{name}` isn't a component name")));
    }
    let mut context: HashMap<String, Value> = HashMap::new();
    let mut attributes = Vec::new();
    let mut caller = None;
    for key in kwargs.args().map(str::to_string).collect::<Vec<_>>() {
        let value: Value = kwargs.get(&key)?;
        if key == "caller" {
            caller = Some(value);
            continue;
        }
        match value.as_str() {
            Some(text) => attributes.push(format!("{}=\"{}\"", key.replace('_', "-"), escape(text))),
            None if value.is_true() && value.kind() == minijinja::value::ValueKind::Bool => {
                attributes.push(key.replace('_', "-"))
            }
            None => {}
        }
        context.insert(key, value);
    }

    // The body runs first, so named slots inside it are known before the component renders.
    SLOTS.with(|s| s.borrow_mut().push(HashMap::new()));
    let body = caller.map(|c| c.call(state, &[])).transpose();
    let named = SLOTS.with(|s| s.borrow_mut().pop()).unwrap_or_default();
    let body = body?;

    for (slot, html) in named {
        context.insert(slot, Value::from_safe_string(html));
    }
    context.insert(
        "slot".into(),
        Value::from_safe_string(body.map(|b| b.to_string()).unwrap_or_default().trim().to_string()),
    );
    context.insert("attributes".into(), Value::from_safe_string(attributes.join(" ")));

    let file = format!("components/{}.html", name.replace('.', "/"));
    let html = state.env().get_template(&file)?.render(Value::from_serialize(&context))?;
    Ok(Value::from_safe_string(html))
}

/// `{% filter slot("title") %}…{% endfilter %}`: hands the content to the component being built.
pub(crate) fn slot(value: String, name: String) -> Value {
    SLOTS.with(|s| {
        if let Some(frame) = s.borrow_mut().last_mut() {
            frame.insert(name, value.trim().to_string());
        }
    });
    Value::from_safe_string(String::new())
}

/// `{% filter push("scripts") %}…{% endfilter %}` adds to a stack.
pub(crate) fn push(value: String, name: String) -> Value {
    STACKS.with(|s| s.borrow_mut().entry(name).or_default().push(value));
    Value::from_safe_string(String::new())
}

fn marker(name: &str) -> String {
    format!("<!--rustvel-stack:{name}-->")
}

/// Where a stack goes. It's filled after the whole page renders, so pushes from later blocks still land.
pub(crate) fn stack(name: String) -> Value {
    Value::from_safe_string(marker(&name))
}

/// Renders with a fresh set of stacks, then fills the stack markers.
pub(crate) fn with_stacks(render: impl FnOnce() -> Result<String, Error>) -> Result<String, Error> {
    let outer = STACKS.with(|s| std::mem::take(&mut *s.borrow_mut()));
    let result = render();
    let stacks = STACKS.with(|s| std::mem::replace(&mut *s.borrow_mut(), outer));
    let mut page = result?;
    if page.contains("<!--rustvel-stack:") {
        for (name, items) in &stacks {
            page = page.replace(&marker(name), &items.join("\n"));
        }
        // Stacks nobody pushed to.
        while let Some(start) = page.find("<!--rustvel-stack:") {
            let end = page[start..].find("-->").map_or(page.len(), |e| start + e + 3);
            page.replace_range(start..end, "");
        }
    }
    Ok(page)
}
