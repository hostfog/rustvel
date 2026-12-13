//! Tables described in Rust, written as SQL for whichever database is in use.
//!
//! ```ignore
//! schema.create("posts", |t| {
//!     t.id();
//!     t.foreign_id("user_id").constrained("users").cascade_on_delete();
//!     t.string("title", 120);
//!     t.text("body").nullable();
//!     t.boolean("published").default(false);
//!     t.timestamps();
//! });
//! ```
//!
//! Dates and times are stored as text (`2026-11-30 18:55:00`), and JSON as text, so the same code reads them on
//! every database.

use serde_json::Value;

use crate::grammar::quote;
use crate::Driver;

/// Collects the statements a migration runs.
pub struct Schema {
    driver: Driver,
    pub(crate) statements: Vec<String>,
}

impl Schema {
    pub fn new(driver: Driver) -> Self {
        Self { driver, statements: Vec::new() }
    }

    pub fn driver(&self) -> Driver {
        self.driver
    }

    pub fn create(&mut self, table: &str, define: impl FnOnce(&mut Blueprint)) {
        let mut t = Blueprint::new(table);
        define(&mut t);
        let q = |n: &str| quote(self.driver, n);
        let mut parts: Vec<String> = t.columns.iter().map(|c| c.sql(self.driver)).collect();
        for c in &t.columns {
            if let Some((table, column, on_delete)) = &c.references {
                let mut fk = format!("FOREIGN KEY ({}) REFERENCES {} ({})", q(&c.name), q(table), q(column));
                if let Some(action) = on_delete {
                    fk.push_str(&format!(" ON DELETE {action}"));
                }
                parts.push(fk);
            }
        }
        for cols in &t.primary {
            parts.push(format!("PRIMARY KEY ({})", list(self.driver, cols)));
        }
        self.statements.push(format!("CREATE TABLE {} ({})", q(table), parts.join(", ")));
        self.push_indexes(&t);
    }

    /// Changes a table: new columns, indexes and dropped columns.
    pub fn table(&mut self, table: &str, define: impl FnOnce(&mut Blueprint)) {
        let mut t = Blueprint::new(table);
        define(&mut t);
        let q = |n: &str| quote(self.driver, n);
        for c in &t.columns {
            self.statements.push(format!("ALTER TABLE {} ADD COLUMN {}", q(table), c.sql(self.driver)));
        }
        for name in &t.drops {
            self.statements.push(format!("ALTER TABLE {} DROP COLUMN {}", q(table), q(name)));
        }
        for (from, to) in &t.renames {
            self.statements.push(format!("ALTER TABLE {} RENAME COLUMN {} TO {}", q(table), q(from), q(to)));
        }
        self.push_indexes(&t);
    }

    pub fn drop(&mut self, table: &str) {
        self.statements.push(format!("DROP TABLE {}", quote(self.driver, table)));
    }

    pub fn drop_if_exists(&mut self, table: &str) {
        self.statements.push(format!("DROP TABLE IF EXISTS {}", quote(self.driver, table)));
    }

    pub fn rename(&mut self, from: &str, to: &str) {
        let (from, to) = (quote(self.driver, from), quote(self.driver, to));
        self.statements.push(format!("ALTER TABLE {from} RENAME TO {to}"));
    }

    /// Any SQL, for what the builder doesn't cover.
    pub fn raw(&mut self, sql: &str) {
        self.statements.push(sql.to_string());
    }

    fn push_indexes(&mut self, t: &Blueprint) {
        for (cols, unique) in &t.indexes {
            let name = format!("{}_{}_{}", t.table, cols.join("_"), if *unique { "unique" } else { "index" });
            let kind = if *unique { "UNIQUE INDEX" } else { "INDEX" };
            let (name, table) = (quote(self.driver, &name), quote(self.driver, &t.table));
            self.statements.push(format!("CREATE {kind} {name} ON {table} ({})", list(self.driver, cols)));
        }
        for cols in &t.drop_indexes {
            let name = quote(self.driver, &format!("{}_{}_index", t.table, cols.join("_")));
            self.statements.push(match self.driver {
                Driver::MySql => format!("DROP INDEX {name} ON {}", quote(self.driver, &t.table)),
                _ => format!("DROP INDEX {name}"),
            });
        }
    }
}

fn list(driver: Driver, cols: &[String]) -> String {
    cols.iter().map(|c| quote(driver, c)).collect::<Vec<_>>().join(", ")
}

/// The columns and indexes of one table.
pub struct Blueprint {
    table: String,
    columns: Vec<Column>,
    indexes: Vec<(Vec<String>, bool)>,
    primary: Vec<Vec<String>>,
    drops: Vec<String>,
    renames: Vec<(String, String)>,
    drop_indexes: Vec<Vec<String>>,
}

#[derive(Debug, Clone)]
enum Kind {
    Id,
    String(u32),
    Text,
    Integer,
    BigInteger,
    Boolean,
    Double,
    Date,
    DateTime,
    Json,
    Uuid,
    Binary,
    ForeignId,
}

/// One column, with its modifiers chained on: `t.string("email", 255).unique()`.
#[derive(Debug, Clone)]
pub struct Column {
    name: String,
    kind: Kind,
    nullable: bool,
    default: Option<Value>,
    unique: bool,
    references: Option<(String, String, Option<&'static str>)>,
}

impl Column {
    pub fn nullable(&mut self) -> &mut Self {
        self.nullable = true;
        self
    }

    pub fn default(&mut self, value: impl Into<Value>) -> &mut Self {
        self.default = Some(value.into());
        self
    }

    pub fn unique(&mut self) -> &mut Self {
        self.unique = true;
        self
    }

    /// A foreign key to `table.id`.
    pub fn constrained(&mut self, table: &str) -> &mut Self {
        self.references = Some((table.to_string(), "id".to_string(), None));
        self
    }

    /// A foreign key to `table.column`.
    pub fn references(&mut self, column: &str, table: &str) -> &mut Self {
        self.references = Some((table.to_string(), column.to_string(), None));
        self
    }

    pub fn cascade_on_delete(&mut self) -> &mut Self {
        if let Some(r) = &mut self.references {
            r.2 = Some("CASCADE");
        }
        self
    }

    pub fn null_on_delete(&mut self) -> &mut Self {
        self.nullable = true;
        if let Some(r) = &mut self.references {
            r.2 = Some("SET NULL");
        }
        self
    }

    fn sql(&self, driver: Driver) -> String {
        use Driver::*;
        let ty = match (&self.kind, driver) {
            (Kind::Id, Sqlite) => return format!("{} INTEGER PRIMARY KEY AUTOINCREMENT", quote(driver, &self.name)),
            (Kind::Id, Postgres) => return format!("{} BIGSERIAL PRIMARY KEY", quote(driver, &self.name)),
            (Kind::Id, MySql) => {
                return format!("{} BIGINT UNSIGNED AUTO_INCREMENT PRIMARY KEY", quote(driver, &self.name))
            }
            (Kind::String(n), _) => format!("VARCHAR({n})"),
            (Kind::Text | Kind::Json, MySql) => "LONGTEXT".into(),
            (Kind::Text | Kind::Json, _) => "TEXT".into(),
            (Kind::Integer, _) => "INTEGER".into(),
            (Kind::BigInteger, _) => "BIGINT".into(),
            // Matches the type of `id` on each database, as a foreign key must.
            (Kind::ForeignId, MySql) => "BIGINT UNSIGNED".into(),
            (Kind::ForeignId, _) => "BIGINT".into(),
            // What each database's driver can hand back as a plain value: 0/1 on SQLite and MySQL.
            (Kind::Boolean, Postgres) => "BOOLEAN".into(),
            (Kind::Boolean, MySql) => "SMALLINT".into(),
            (Kind::Boolean, Sqlite) => "INTEGER".into(),
            (Kind::Double, Postgres) => "DOUBLE PRECISION".into(),
            (Kind::Double, MySql) => "DOUBLE".into(),
            (Kind::Double, Sqlite) => "REAL".into(),
            (Kind::Date, _) => "VARCHAR(10)".into(),
            (Kind::DateTime, _) => "VARCHAR(19)".into(),
            (Kind::Uuid, _) => "CHAR(36)".into(),
            (Kind::Binary, Postgres) => "BYTEA".into(),
            (Kind::Binary, MySql) => "LONGBLOB".into(),
            (Kind::Binary, Sqlite) => "BLOB".into(),
        };
        let mut out = format!("{} {ty}", quote(driver, &self.name));
        out.push_str(if self.nullable { " NULL" } else { " NOT NULL" });
        if let Some(default) = &self.default {
            out.push_str(" DEFAULT ");
            out.push_str(&match (default, driver) {
                (Value::Bool(b), Postgres) => b.to_string().to_uppercase(),
                (Value::Bool(b), _) => u8::from(*b).to_string(),
                (Value::Number(n), _) => n.to_string(),
                (Value::Null, _) => "NULL".into(),
                (Value::String(s), _) => format!("'{}'", s.replace('\'', "''")),
                (other, _) => format!("'{}'", other.to_string().replace('\'', "''")),
            });
        }
        if self.unique {
            out.push_str(" UNIQUE");
        }
        out
    }
}

macro_rules! column_fns {
    ($($(#[$doc:meta])* $fn_name:ident => $kind:expr;)*) => {$(
        $(#[$doc])*
        pub fn $fn_name(&mut self, name: &str) -> &mut Column {
            self.add(name, $kind)
        }
    )*};
}

impl Blueprint {
    fn new(table: &str) -> Self {
        Self {
            table: table.to_string(),
            columns: Vec::new(),
            indexes: Vec::new(),
            primary: Vec::new(),
            drops: Vec::new(),
            renames: Vec::new(),
            drop_indexes: Vec::new(),
        }
    }

    fn add(&mut self, name: &str, kind: Kind) -> &mut Column {
        self.columns.push(Column {
            name: name.to_string(),
            kind,
            nullable: false,
            default: None,
            unique: false,
            references: None,
        });
        self.columns.last_mut().expect("just pushed")
    }

    /// An auto-incrementing `id` primary key.
    pub fn id(&mut self) -> &mut Column {
        self.add("id", Kind::Id)
    }

    pub fn string(&mut self, name: &str, length: u32) -> &mut Column {
        self.add(name, Kind::String(length))
    }

    column_fns! {
        text => Kind::Text;
        integer => Kind::Integer;
        big_integer => Kind::BigInteger;
        boolean => Kind::Boolean;
        /// A floating-point number. Keep money in whole pence or cents with `big_integer`.
        double => Kind::Double;
        /// `2026-11-30`, as text.
        date => Kind::Date;
        /// `2026-11-30 18:55:00`, as text.
        datetime => Kind::DateTime;
        json => Kind::Json;
        uuid => Kind::Uuid;
        binary => Kind::Binary;
        /// A `BIGINT` meant to point at another table's `id`: chain `.constrained("users")`.
        foreign_id => Kind::ForeignId;
    }

    /// Nullable `created_at` and `updated_at`, filled in by models.
    pub fn timestamps(&mut self) {
        self.datetime("created_at").nullable();
        self.datetime("updated_at").nullable();
    }

    /// `<name>_type` and `<name>_id`, indexed, for polymorphic relations: `t.morphs("commentable")`.
    pub fn morphs(&mut self, name: &str) {
        self.string(&format!("{name}_type"), 100);
        self.big_integer(&format!("{name}_id"));
        self.index(&[&format!("{name}_type"), &format!("{name}_id")]);
    }

    /// A nullable `deleted_at`, for models with soft deletes.
    pub fn soft_deletes(&mut self) {
        self.datetime("deleted_at").nullable();
    }

    /// A nullable `remember_token`, for "remember me" sign-in.
    pub fn remember_token(&mut self) {
        self.string("remember_token", 100).nullable();
    }

    pub fn index(&mut self, columns: &[&str]) {
        self.indexes.push((columns.iter().map(|c| c.to_string()).collect(), false));
    }

    pub fn unique(&mut self, columns: &[&str]) {
        self.indexes.push((columns.iter().map(|c| c.to_string()).collect(), true));
    }

    /// A primary key over several columns, for pivot tables.
    pub fn primary(&mut self, columns: &[&str]) {
        self.primary.push(columns.iter().map(|c| c.to_string()).collect());
    }

    pub fn drop_column(&mut self, name: &str) {
        self.drops.push(name.to_string());
    }

    pub fn rename_column(&mut self, from: &str, to: &str) {
        self.renames.push((from.to_string(), to.to_string()));
    }

    pub fn drop_index(&mut self, columns: &[&str]) {
        self.drop_indexes.push(columns.iter().map(|c| c.to_string()).collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn posts(driver: Driver) -> Vec<String> {
        let mut s = Schema::new(driver);
        s.create("posts", |t| {
            t.id();
            t.foreign_id("user_id").constrained("users").cascade_on_delete();
            t.string("title", 120).unique();
            t.boolean("published").default(false);
            t.timestamps();
            t.index(&["published"]);
        });
        s.statements
    }

    #[test]
    fn sqlite() {
        let sql = posts(Driver::Sqlite);
        assert_eq!(
            sql[0],
            r#"CREATE TABLE "posts" ("id" INTEGER PRIMARY KEY AUTOINCREMENT, "user_id" BIGINT NOT NULL, "title" VARCHAR(120) NOT NULL UNIQUE, "published" INTEGER NOT NULL DEFAULT 0, "created_at" VARCHAR(19) NULL, "updated_at" VARCHAR(19) NULL, FOREIGN KEY ("user_id") REFERENCES "users" ("id") ON DELETE CASCADE)"#
        );
        assert_eq!(sql[1], r#"CREATE INDEX "posts_published_index" ON "posts" ("published")"#);
    }

    #[test]
    fn postgres_and_mysql() {
        assert!(posts(Driver::Postgres)[0].contains(r#""id" BIGSERIAL PRIMARY KEY"#));
        assert!(posts(Driver::Postgres)[0].contains("DEFAULT FALSE"));
        let my = posts(Driver::MySql);
        assert!(my[0].starts_with("CREATE TABLE `posts` (`id` BIGINT UNSIGNED AUTO_INCREMENT PRIMARY KEY"));
        assert!(my[0].contains("`published` SMALLINT NOT NULL DEFAULT 0"));
    }
}
