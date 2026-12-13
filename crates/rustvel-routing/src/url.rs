//! URLs from route names: `route("posts.show", post.id)`.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::RwLock;

static NAMES: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);

/// Makes these names the ones [`route`] looks up. `App` calls this once its routes are loaded.
pub fn publish(names: HashMap<String, String>) {
    *NAMES.write().unwrap_or_else(|e| e.into_inner()) = Some(names);
}

/// The path for a named route, its `{params}` filled in order.
///
/// ```ignore
/// route("home", ())                  // "/"
/// route("posts.show", 42)            // "/posts/42"
/// route("posts.comments", [7, 3])    // "/posts/7/comments/3"
/// ```
///
/// An unknown name is a bug in the app: it's logged and `#` is returned, so a page still renders.
pub fn route(name: &str, params: impl RouteParams) -> String {
    let names = NAMES.read().unwrap_or_else(|e| e.into_inner());
    let Some(path) = names.as_ref().and_then(|n| n.get(name)) else {
        tracing::error!("no route is named `{name}`");
        return "#".to_string();
    };
    fill(path, &params.values())
}

/// Whether a route with this name exists.
pub fn has(name: &str) -> bool {
    NAMES.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|n| n.contains_key(name))
}

fn fill(path: &str, values: &[String]) -> String {
    let mut values = values.iter();
    path.split('/')
        .map(|segment| match segment.starts_with('{') && segment.ends_with('}') {
            true => values.next().map(|v| encode(v)).unwrap_or_else(|| segment.to_string()),
            false => segment.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Percent-encodes a path segment, keeping the characters that are safe in one.
fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Values for a route's `{params}`: nothing, one value, or an array of them.
pub trait RouteParams {
    fn values(&self) -> Vec<String>;
}

impl RouteParams for () {
    fn values(&self) -> Vec<String> {
        Vec::new()
    }
}

impl<T: Display, const N: usize> RouteParams for [T; N] {
    fn values(&self) -> Vec<String> {
        self.iter().map(ToString::to_string).collect()
    }
}

impl<T: Display> RouteParams for &[T] {
    fn values(&self) -> Vec<String> {
        self.iter().map(ToString::to_string).collect()
    }
}

macro_rules! single_param {
    ($($t:ty),*) => {$(
        impl RouteParams for $t {
            fn values(&self) -> Vec<String> {
                vec![self.to_string()]
            }
        }
    )*};
}

single_param!(i32, i64, u32, u64, usize, &str, String, &String);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_params_in_order() {
        assert_eq!(fill("/posts/{post}/comments/{comment}", &["7".into(), "3".into()]), "/posts/7/comments/3");
        assert_eq!(fill("/", &[]), "/");
        assert_eq!(fill("/posts/{post}", &[]), "/posts/{post}");
    }

    #[test]
    fn encodes_values() {
        assert_eq!(fill("/tags/{tag}", &["rust & go/x".into()]), "/tags/rust%20%26%20go%2Fx");
    }
}
