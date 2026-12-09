//! Writes SQL for each database: identifier quoting, placeholders and the odd differences.

use serde_json::Value;

use crate::Driver;

/// SQL text with its values, placeholders already numbered for the database.
#[derive(Debug, Clone)]
pub(crate) struct Sql {
    pub(crate) driver: Driver,
    pub(crate) text: String,
    pub(crate) binds: Vec<Value>,
}

impl Sql {
    pub(crate) fn new(driver: Driver) -> Self {
        Self { driver, text: String::new(), binds: Vec::new() }
    }

    /// Raw SQL written with `?` placeholders, renumbered as `$1, $2...` for Postgres.
    pub(crate) fn raw(driver: Driver, sql: &str, binds: &[Value]) -> Self {
        let mut out = Self::new(driver);
        out.push_raw(sql, binds);
        out
    }

    pub(crate) fn push(&mut self, text: &str) -> &mut Self {
        self.text.push_str(text);
        self
    }

    /// Adds a value: a placeholder, or a literal `NULL` (so Postgres needn't guess its type).
    pub(crate) fn value(&mut self, value: &Value) -> &mut Self {
        if value.is_null() {
            self.text.push_str("NULL");
        } else {
            self.binds.push(value.clone());
            match self.driver {
                Driver::Postgres => self.text.push_str(&format!("${}", self.binds.len())),
                _ => self.text.push('?'),
            }
        }
        self
    }

    pub(crate) fn push_raw(&mut self, sql: &str, binds: &[Value]) {
        let mut values = binds.iter();
        for part in sql.split_inclusive('?') {
            match part.strip_suffix('?') {
                Some(text) => {
                    self.text.push_str(text);
                    match values.next() {
                        Some(v) => {
                            self.value(v);
                        }
                        None => self.text.push('?'),
                    }
                }
                None => self.text.push_str(part),
            }
        }
    }

    pub(crate) fn ident(&mut self, name: &str) -> &mut Self {
        let quoted = quote(self.driver, name);
        self.text.push_str(&quoted);
        self
    }
}

/// Quotes `users.name` as `"users"."name"` (backticks on MySQL). Expressions such as `count(*)` or `name as n`
/// are kept, minus any character that could end the expression (quotes, `;`, `-`, `=` and so on). Still, never build
/// a column name from user input: check it against a list of allowed columns first.
pub(crate) fn quote(driver: Driver, name: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '*';
    if name.chars().all(plain) && !name.chars().all(|c| c.is_ascii_digit()) {
        let q = if driver == Driver::MySql { '`' } else { '"' };
        return name
            .split('.')
            .map(|part| if part == "*" { "*".to_string() } else { format!("{q}{part}{q}") })
            .collect::<Vec<_>>()
            .join(".");
    }
    name.chars().filter(|&c| plain(c) || c == '(' || c == ')' || c == ',' || c == ' ').collect()
}

/// Comparison operators a `where` accepts. Anything else is refused, so an operator can never carry SQL.
pub(crate) fn check_operator(op: &str) -> String {
    let op = op.trim().to_ascii_lowercase();
    const OK: &[&str] = &["=", "!=", "<>", "<", ">", "<=", ">=", "like", "not like", "ilike", "not ilike"];
    assert!(OK.contains(&op.as_str()), "`{op}` isn't a comparison operator a query accepts");
    op
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn quotes_per_database() {
        assert_eq!(quote(Driver::Sqlite, "users.name"), r#""users"."name""#);
        assert_eq!(quote(Driver::MySql, "users.*"), "`users`.*");
        assert_eq!(quote(Driver::Postgres, "count(*) as n"), "count(*) as n");
        assert_eq!(quote(Driver::Sqlite, "name\"; drop table users; --"), "name drop table users ");
        assert_eq!(quote(Driver::Sqlite, "1"), "1");
    }

    #[test]
    fn numbers_placeholders_for_postgres() {
        let sql = Sql::raw(Driver::Postgres, "a = ? and b = ? and c = ?", &[json!(1), Value::Null, json!("x")]);
        assert_eq!(sql.text, "a = $1 and b = NULL and c = $2");
        assert_eq!(sql.binds.len(), 2);
        let sql = Sql::raw(Driver::MySql, "a = ?", &[json!(1)]);
        assert_eq!(sql.text, "a = ?");
    }

    #[test]
    #[should_panic(expected = "isn't a comparison operator")]
    fn refuses_odd_operators() {
        check_operator("= 1; drop table users; --");
    }
}
