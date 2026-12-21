//! A table scripted, as SQL Server Management Studio's "Script Table as": the statements that
//! make it (CREATE: the table, its indexes and its triggers), drop it, or start a SELECT, INSERT,
//! UPDATE or DELETE of it - and its triggers and indexes read, each with the statement that makes
//! it. The INSERT, UPDATE and DELETE are templates: `<name, TYPE>` and `<search condition>` stand
//! where the person writes values, so they do not run until written (SSMS's own way).

use crate::{quote_std, Connection, Kind};

/// A trigger of a table: its name and the statement that makes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TriggerDef {
    pub name: String,
    pub sql: String,
}

/// The statements of a script, each ending with `;`, a blank line between.
fn joined(parts: &[String]) -> String {
    parts.iter().map(|s| s.trim().trim_end_matches(';').trim_end().to_string()).filter(|s| !s.is_empty()).map(|s| s + ";").collect::<Vec<_>>().join("\n\n") + "\n"
}

/// `SELECT a,\n       b\nFROM t;`, the columns quoted already.
pub fn select_script(table: &str, columns: &[String]) -> String {
    let cols = if columns.is_empty() { "*".to_string() } else { columns.join(",\n       ") };
    format!("SELECT {cols}\nFROM {table};\n")
}

/// `INSERT INTO t\n    (a, b)\nVALUES\n    (<a, INT>, <b, TEXT>);` - each column as (quoted, name, type).
pub fn insert_script(table: &str, columns: &[(String, String, String)]) -> String {
    let names: Vec<&str> = columns.iter().map(|c| c.0.as_str()).collect();
    let marks: Vec<String> = columns.iter().map(|c| format!("<{}, {}>", c.1, c.2)).collect();
    format!("INSERT INTO {table}\n    ({})\nVALUES\n    ({});\n", names.join(", "), marks.join(", "))
}

/// `UPDATE t\nSET a = <a, INT>,\n    b = <b, TEXT>\nWHERE <search condition>;`.
pub fn update_script(table: &str, columns: &[(String, String, String)]) -> String {
    let set: Vec<String> = columns.iter().map(|c| format!("{} = <{}, {}>", c.0, c.1, c.2)).collect();
    format!("UPDATE {table}\nSET {}\nWHERE <search condition>;\n", set.join(",\n    "))
}

/// `DELETE FROM t\nWHERE <search condition>;`.
pub fn delete_script(table: &str) -> String {
    format!("DELETE FROM {table}\nWHERE <search condition>;\n")
}

impl Connection {
    /// A table's triggers, by name.
    pub fn triggers(&self, database: &str, table: &str) -> Result<Vec<TriggerDef>, String> {
        match self.kind {
            Kind::Sqlite => Ok(self.strings(None, "SELECT name, sql FROM sqlite_master WHERE type = 'trigger' AND tbl_name = ? ORDER BY name", &[Some(table)])?.into_iter().map(|r| TriggerDef { name: r[0].clone(), sql: r[1].clone() + ";" }).collect()),
            Kind::MySql => {
                let rows = self.strings(Some(database), "SELECT TRIGGER_NAME, ACTION_TIMING, EVENT_MANIPULATION, ACTION_STATEMENT FROM information_schema.TRIGGERS WHERE EVENT_OBJECT_SCHEMA = ? AND EVENT_OBJECT_TABLE = ? ORDER BY TRIGGER_NAME", &[Some(database), Some(table)])?;
                Ok(rows.into_iter().map(|r| TriggerDef { sql: format!("CREATE TRIGGER {} {} {} ON {} FOR EACH ROW {};", self.q(&r[0]), r[1], r[2], self.table_ref(database, table), r[3].trim_end_matches(';')), name: r[0].clone() }).collect())
            }
            Kind::Postgres => {
                let rel = self.table_ref(database, table);
                let rows = self.strings(Some(database), "SELECT tgname, pg_get_triggerdef(oid, true) FROM pg_trigger WHERE tgrelid = $1::regclass AND NOT tgisinternal ORDER BY 1", &[Some(&rel)])?;
                Ok(rows.into_iter().map(|r| TriggerDef { name: r[0].clone(), sql: r[1].clone() + ";" }).collect())
            }
            // Not read yet from Firebird's and SQL Server's catalogs; Redis and MongoDB have none.
            Kind::Firebird | Kind::SqlServer | Kind::Redis | Kind::MongoDb => Ok(Vec::new()),
        }
    }

    /// The statement that makes index `name` of `table` as it is now.
    pub fn index_script(&self, database: &str, table: &str, name: &str) -> Result<String, String> {
        let found = match self.kind {
            Kind::Sqlite => self.strings(None, "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = ? AND sql IS NOT NULL", &[Some(name)])?.into_iter().next().and_then(|r| r.into_iter().next()),
            Kind::Postgres => {
                let rel = self.table_ref(database, table);
                self.strings(Some(database), "SELECT pg_get_indexdef(i.indexrelid) FROM pg_index i JOIN pg_class c ON c.oid = i.indexrelid WHERE i.indrelid = $1::regclass AND c.relname = $2", &[Some(&rel), Some(name)])?.into_iter().next().and_then(|r| r.into_iter().next())
            }
            Kind::MySql | Kind::Firebird | Kind::SqlServer | Kind::Redis | Kind::MongoDb => None,
        };
        match found {
            Some(sql) => Ok(sql + ";"),
            None => {
                let d = self.table_def(database, table)?;
                let i = d.indexes.iter().find(|i| i.name == name).ok_or_else(|| format!("no index {name} on {table}"))?;
                Ok(self.index_sql(database, table, i) + ";")
            }
        }
    }

    /// The statement that drops index `name` of `table`.
    pub fn drop_index_script(&self, database: &str, table: &str, name: &str) -> String {
        self.drop_index_sql(database, table, name) + ";"
    }

    /// The statement that drops trigger `name` of `table`.
    pub fn drop_trigger_script(&self, database: &str, table: &str, name: &str) -> String {
        match self.kind {
            Kind::Sqlite => format!("DROP TRIGGER {};", quote_std(name)),
            Kind::MySql => format!("DROP TRIGGER {}.{};", self.q(database), self.q(name)),
            Kind::Postgres => format!("DROP TRIGGER {} ON {};", quote_std(name), self.table_ref(database, table)),
            Kind::Firebird | Kind::SqlServer => format!("DROP TRIGGER {};", quote_std(name)),
            Kind::Redis | Kind::MongoDb => String::new(),
        }
    }

    /// Script Table as CREATE: the statement that makes the table (or view) as it is, then its
    /// indexes and triggers.
    pub fn create_script(&self, database: &str, table: &str, view: bool) -> Result<String, String> {
        let mut parts = Vec::new();
        match self.kind {
            // The statement as it was written, kept by the file; its indexes' and triggers' too.
            Kind::Sqlite => {
                parts.push(self.create_sql(database, table)?);
                if !view {
                    parts.extend(self.strings(None, "SELECT sql FROM sqlite_master WHERE type = 'index' AND tbl_name = ? AND sql IS NOT NULL ORDER BY name", &[Some(table)])?.into_iter().filter_map(|r| r.into_iter().next()));
                }
            }
            // SHOW CREATE TABLE (or VIEW) has the indexes and foreign keys in it.
            Kind::MySql => parts.push(self.create_sql(database, table)?),
            Kind::Postgres if view => {
                let rel = self.table_ref(database, table);
                let def = self.strings(Some(database), "SELECT pg_get_viewdef($1::regclass, true)", &[Some(&rel)])?.into_iter().next().and_then(|r| r.into_iter().next()).unwrap_or_default();
                parts.push(format!("CREATE VIEW {rel} AS\n{}", def.trim_end().trim_end_matches(';')));
            }
            Kind::Redis | Kind::MongoDb => return Err(format!("{} has no CREATE statement", self.kind.name())),
            Kind::Postgres | Kind::Firebird | Kind::SqlServer => {
                let d = self.table_def(database, table)?;
                parts.push(self.create_sql_of(database, table, &d));
                for i in &d.indexes {
                    parts.push(self.index_script(database, table, &i.name)?);
                }
            }
        }
        parts.extend(self.triggers(database, table)?.into_iter().map(|t| t.sql));
        Ok(joined(&parts))
    }

    /// Script Table as DROP.
    pub fn drop_script(&self, database: &str, table: &str, view: bool) -> String {
        format!("DROP {} {};\n", if view { "VIEW" } else { "TABLE" }, self.table_ref(database, table))
    }

    /// Script Table as DROP And CREATE.
    pub fn drop_create_script(&self, database: &str, table: &str, view: bool) -> Result<String, String> {
        Ok(format!("{}\n{}", self.drop_script(database, table, view), self.create_script(database, table, view)?))
    }

    /// Script Table as SELECT: every column by name.
    pub fn select_script(&self, database: &str, table: &str) -> Result<String, String> {
        let cols: Vec<String> = self.columns(database, table)?.iter().map(|c| self.q(&c.name)).collect();
        Ok(select_script(&self.table_ref(database, table), &cols))
    }

    /// The columns a row is written with: those the database numbers itself left out (as SSMS
    /// leaves out an identity) - SQLite's lone INTEGER PRIMARY KEY too, which is the row's number.
    fn written_columns(&self, database: &str, table: &str) -> Result<Vec<(String, String, String)>, String> {
        let d = self.table_def(database, table)?;
        let pks = d.columns.iter().filter(|c| c.pk).count();
        let numbered = |c: &crate::schema::ColDef| c.auto || (self.kind == Kind::Sqlite && c.pk && pks == 1 && c.ty.eq_ignore_ascii_case("INTEGER"));
        Ok(d.columns.iter().filter(|c| !numbered(c)).map(|c| (self.q(&c.name), c.name.clone(), c.ty.clone())).collect())
    }

    /// Script Table as INSERT: a template, `<name, TYPE>` where each value goes.
    pub fn insert_script(&self, database: &str, table: &str) -> Result<String, String> {
        Ok(insert_script(&self.table_ref(database, table), &self.written_columns(database, table)?))
    }

    /// Script Table as UPDATE: a template, the rows to change still to be written.
    pub fn update_script(&self, database: &str, table: &str) -> Result<String, String> {
        Ok(update_script(&self.table_ref(database, table), &self.written_columns(database, table)?))
    }

    /// Script Table as DELETE: a template, the rows to delete still to be written.
    pub fn delete_script(&self, database: &str, table: &str) -> String {
        delete_script(&self.table_ref(database, table))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_in_ssms_shape() {
        let cols = vec![("`name`".to_string(), "name".to_string(), "VARCHAR(50)".to_string()), ("`qty`".to_string(), "qty".to_string(), "INT".to_string())];
        assert_eq!(select_script("`t`", &["`id`".into(), "`name`".into()]), "SELECT `id`,\n       `name`\nFROM `t`;\n");
        assert_eq!(insert_script("`t`", &cols), "INSERT INTO `t`\n    (`name`, `qty`)\nVALUES\n    (<name, VARCHAR(50)>, <qty, INT>);\n");
        assert_eq!(update_script("`t`", &cols), "UPDATE `t`\nSET `name` = <name, VARCHAR(50)>,\n    `qty` = <qty, INT>\nWHERE <search condition>;\n");
        assert_eq!(delete_script("`t`"), "DELETE FROM `t`\nWHERE <search condition>;\n");
        assert_eq!(joined(&["CREATE TABLE t (a);".into(), "".into(), "CREATE INDEX i ON t (a)".into()]), "CREATE TABLE t (a);\n\nCREATE INDEX i ON t (a);\n");
    }

    /// A SQLite file: a table with an index and a trigger, scripted, dropped and made again from
    /// its own script.
    #[test]
    fn a_sqlite_table_scripted_and_made_again() {
        let path = std::env::temp_dir().join(format!("phai-script-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let c = Connection { host: path.to_string_lossy().to_string(), kind: Kind::Sqlite, ..Default::default() };
        c.query(None, "CREATE TABLE item (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, qty INT DEFAULT 0); CREATE INDEX ix_item_name ON item (name); CREATE TABLE log (what TEXT); CREATE TRIGGER item_added AFTER INSERT ON item BEGIN INSERT INTO log VALUES (new.name); END; CREATE VIEW big AS SELECT * FROM item WHERE qty > 10;").unwrap();
        let tr = c.triggers("main", "item").unwrap();
        assert_eq!(tr.len(), 1);
        assert_eq!(tr[0].name, "item_added");
        assert!(tr[0].sql.starts_with("CREATE TRIGGER item_added AFTER INSERT ON item") && tr[0].sql.ends_with("END;"), "{}", tr[0].sql);
        assert_eq!(c.index_script("main", "item", "ix_item_name").unwrap(), "CREATE INDEX ix_item_name ON item (name);");
        assert_eq!(c.drop_index_script("main", "item", "ix_item_name"), "DROP INDEX \"ix_item_name\";");
        assert_eq!(c.drop_trigger_script("main", "item", "item_added"), "DROP TRIGGER \"item_added\";");
        let create = c.create_script("main", "item", false).unwrap();
        assert!(create.starts_with("CREATE TABLE item (id INTEGER PRIMARY KEY AUTOINCREMENT"), "{create}");
        assert!(create.contains("\n\nCREATE INDEX ix_item_name ON item (name);\n\nCREATE TRIGGER item_added"), "{create}");
        assert_eq!(c.create_script("main", "big", true).unwrap(), "CREATE VIEW big AS SELECT * FROM item WHERE qty > 10;\n");
        assert_eq!(c.select_script("main", "item").unwrap(), "SELECT \"id\",\n       \"name\",\n       \"qty\"\nFROM \"item\";\n");
        assert_eq!(c.insert_script("main", "item").unwrap(), "INSERT INTO \"item\"\n    (\"name\", \"qty\")\nVALUES\n    (<name, TEXT>, <qty, INT>);\n", "the numbered key left out");
        assert!(c.update_script("main", "item").unwrap().ends_with("WHERE <search condition>;\n"));
        assert_eq!(c.delete_script("main", "item"), "DELETE FROM \"item\"\nWHERE <search condition>;\n");
        // DROP And CREATE, run: the table, its index and its trigger are back, and they work.
        let again = c.drop_create_script("main", "item", false).unwrap();
        assert!(again.starts_with("DROP TABLE \"item\";\n\nCREATE TABLE item"), "{again}");
        c.query(None, &again).unwrap();
        assert_eq!(c.table_def("main", "item").unwrap().indexes.len(), 1);
        c.query(None, "INSERT INTO item (name) VALUES ('ไผ่')").unwrap();
        assert_eq!(c.query(None, "SELECT what FROM log").unwrap().rows, vec![vec!["ไผ่".to_string()]], "the trigger made again");
        // A lone INTEGER PRIMARY KEY numbers the row itself: left out as well.
        c.query(None, "CREATE TABLE tag (id INTEGER PRIMARY KEY, label TEXT)").unwrap();
        assert_eq!(c.insert_script("main", "tag").unwrap(), "INSERT INTO \"tag\"
    (\"label\")
VALUES
    (<label, TEXT>);
");
        // A template does not run until it is written.
        assert!(c.query(None, &c.update_script("main", "item").unwrap()).is_err());
        let _ = std::fs::remove_file(&path);
    }
}
