//! Списки пользователей в SQLite.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Result, Transaction, params};

use crate::draft::Draft;

/// В меню Telegram помещается 50 строк, часть нужна обычным вариантам.
pub const MAX_LISTS: usize = 40;

pub struct Item {
    pub id: i64,
    pub text: String,
    /// Каким по счёту выпал в этом круге, 0 — ещё в игре.
    pub out: u32,
}

pub struct List {
    pub id: i64,
    pub name: String,
    /// Выпавшие варианты не участвуют, пока список не закончится.
    pub knockout: bool,
    pub items: Vec<Item>,
}

impl List {
    pub fn left(&self) -> usize {
        self.items.iter().filter(|item| item.out == 0).count()
    }

    pub fn texts(&self) -> Vec<&str> {
        self.items.iter().map(|item| item.text.as_str()).collect()
    }

    /// Сначала оставшиеся, как в списке, за ними выпавшие в порядке выпадения.
    pub fn by_round(&self) -> Vec<&Item> {
        let mut items: Vec<_> = self.items.iter().collect();
        items.sort_by_key(|item| item.out);
        items
    }
}

pub enum Saved {
    Created(i64),
    /// Список с таким именем уже был, внутри его прежний вид.
    Replaced(i64, List),
    TooMany,
    /// Имя занято другим списком.
    NameTaken,
}

pub struct Store(Connection);

fn key(name: &str) -> String {
    name.to_lowercase()
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn init(db: Connection) -> Result<Self> {
        db.pragma_update(None, "foreign_keys", true)?;
        // AUTOINCREMENT: номера не повторяются, поэтому кнопка от удалённого
        // списка никогда не сработает на новом.
        db.execute_batch(
            "BEGIN;
            CREATE TABLE IF NOT EXISTS lists (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id INTEGER NOT NULL,
                name TEXT NOT NULL,
                name_key TEXT NOT NULL,
                knockout INTEGER NOT NULL DEFAULT 0,
                UNIQUE (user_id, name_key)
            );
            CREATE TABLE IF NOT EXISTS items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                list_id INTEGER NOT NULL REFERENCES lists (id) ON DELETE CASCADE,
                text TEXT NOT NULL,
                out INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS items_list ON items (list_id);
            CREATE TABLE IF NOT EXISTS editing (
                user_id INTEGER PRIMARY KEY,
                list_id INTEGER NOT NULL REFERENCES lists (id) ON DELETE CASCADE
            );
            COMMIT;",
        )?;
        Ok(Self(db))
    }

    /// Все списки пользователя по алфавиту.
    pub fn lists(&self, user: i64) -> Result<Vec<List>> {
        let mut query = self
            .0
            .prepare_cached("SELECT id FROM lists WHERE user_id = ? ORDER BY name_key")?;
        let ids = query
            .query_map([user], |row| row.get(0))?
            .collect::<Result<Vec<i64>>>()?;
        ids.into_iter()
            .filter_map(|id| self.list(user, id).transpose())
            .collect()
    }

    /// Чужой список получить нельзя: владелец проверяется в запросе.
    pub fn list(&self, user: i64, id: i64) -> Result<Option<List>> {
        let head = self
            .0
            .prepare_cached("SELECT name, knockout FROM lists WHERE id = ? AND user_id = ?")?
            .query_row([id, user], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let Some((name, knockout)) = head else {
            return Ok(None);
        };
        let items = self
            .0
            .prepare_cached("SELECT id, text, out FROM items WHERE list_id = ? ORDER BY id")?
            .query_map([id], |row| {
                Ok(Item {
                    id: row.get(0)?,
                    text: row.get(1)?,
                    out: row.get(2)?,
                })
            })?
            .collect::<Result<_>>()?;
        Ok(Some(List {
            id,
            name,
            knockout,
            items,
        }))
    }

    /// Создаёт список, а если пользователь правил существующий, заменяет его.
    pub fn save(&mut self, user: i64, draft: &Draft) -> Result<Saved> {
        let same_name: Option<i64> = self
            .0
            .query_row(
                "SELECT id FROM lists WHERE user_id = ? AND name_key = ?",
                params![user, key(&draft.name)],
                |row| row.get(0),
            )
            .optional()?;
        let editing: Option<i64> = self
            .0
            .query_row(
                "SELECT list_id FROM editing WHERE user_id = ?",
                [user],
                |row| row.get(0),
            )
            .optional()?;
        if editing.is_some() && same_name.is_some() && editing != same_name {
            return Ok(Saved::NameTaken);
        }
        let old = match editing.or(same_name) {
            Some(id) => self.list(user, id)?,
            None => None,
        };
        let count: u32 = self.0.query_row(
            "SELECT count(*) FROM lists WHERE user_id = ?",
            [user],
            |row| row.get(0),
        )?;
        if old.is_none() && count as usize >= MAX_LISTS {
            return Ok(Saved::TooMany);
        }

        let tx = self.0.transaction()?;
        tx.execute("DELETE FROM editing WHERE user_id = ?", [user])?;
        let id = match &old {
            Some(list) => {
                tx.execute(
                    "UPDATE lists SET name = ?, name_key = ? WHERE id = ?",
                    params![draft.name, key(&draft.name), list.id],
                )?;
                tx.execute("DELETE FROM items WHERE list_id = ?", [list.id])?;
                list.id
            }
            None => {
                tx.execute(
                    "INSERT INTO lists (user_id, name, name_key) VALUES (?, ?, ?)",
                    params![user, draft.name, key(&draft.name)],
                )?;
                tx.last_insert_rowid()
            }
        };
        // Кто уже выпал, после правки остаётся выпавшим.
        let mut was_out: Vec<(&str, u32)> = old
            .iter()
            .flat_map(|list| &list.items)
            .filter(|item| item.out > 0)
            .map(|item| (item.text.as_str(), item.out))
            .collect();
        for text in &draft.items {
            let found = was_out.iter().position(|(old, _)| old == text);
            let out = found.map_or(0, |index| was_out.remove(index).1);
            tx.execute(
                "INSERT INTO items (list_id, text, out) VALUES (?, ?, ?)",
                params![id, text, out],
            )?;
        }
        tx.commit()?;
        Ok(match old {
            Some(list) if editing.is_none() => Saved::Replaced(id, list),
            _ => Saved::Created(id),
        })
    }

    pub fn delete(&self, user: i64, id: i64) -> Result<()> {
        self.0
            .execute("DELETE FROM lists WHERE id = ? AND user_id = ?", [id, user])
            .map(drop)
    }

    /// Следующее сообщение пользователя заменит этот список.
    pub fn start_editing(&self, user: i64, id: i64) -> Result<()> {
        self.0
            .execute(
                "INSERT OR REPLACE INTO editing (user_id, list_id)
                SELECT user_id, id FROM lists WHERE id = ? AND user_id = ?",
                [id, user],
            )
            .map(drop)
    }

    pub fn stop_editing(&self, user: i64) -> Result<()> {
        self.0
            .execute("DELETE FROM editing WHERE user_id = ?", [user])
            .map(drop)
    }

    pub fn set_knockout(&self, user: i64, id: i64, on: bool) -> Result<()> {
        self.0
            .execute(
                "UPDATE lists SET knockout = ? WHERE id = ? AND user_id = ?",
                params![on, id, user],
            )
            .map(drop)
    }

    /// Возвращает в игру все варианты.
    pub fn reset(&self, user: i64, id: i64) -> Result<()> {
        self.0
            .execute(
                "UPDATE items SET out = 0 WHERE list_id =
                (SELECT id FROM lists WHERE id = ? AND user_id = ?)",
                [id, user],
            )
            .map(drop)
    }

    /// Вычёркивает вариант после отправки. Если список был исчерпан, начинает новый круг.
    pub fn knock_out(&mut self, user: i64, item: i64) -> Result<()> {
        let tx: Transaction = self.0.transaction()?;
        let list: Option<i64> = tx
            .query_row(
                "SELECT lists.id FROM lists JOIN items ON items.list_id = lists.id
                WHERE items.id = ? AND lists.user_id = ?",
                [item, user],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(list) = list {
            let left: i64 = tx.query_row(
                "SELECT count(*) FROM items WHERE list_id = ? AND out = 0",
                [list],
                |row| row.get(0),
            )?;
            if left == 0 {
                tx.execute("UPDATE items SET out = 0 WHERE list_id = ?", [list])?;
            }
            tx.execute(
                "UPDATE items SET out = 1 + (SELECT max(out) FROM items WHERE list_id = ?)
                WHERE id = ? AND out = 0",
                [list, item],
            )?;
        }
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(name: &str, items: &[&str]) -> Draft {
        Draft {
            name: name.into(),
            items: items.iter().map(|&item| item.into()).collect(),
        }
    }

    fn create(store: &mut Store, user: i64, name: &str, items: &[&str]) -> i64 {
        match store.save(user, &draft(name, items)).unwrap() {
            Saved::Created(id) => id,
            _ => panic!("список не создан"),
        }
    }

    fn left(store: &Store, id: i64) -> Vec<String> {
        let list = store.list(1, id).unwrap().unwrap();
        let left = list.items.into_iter().filter(|item| item.out == 0);
        left.map(|item| item.text).collect()
    }

    fn item(store: &Store, id: i64, index: usize) -> i64 {
        store.list(1, id).unwrap().unwrap().items[index].id
    }

    #[test]
    fn knockout_round() {
        let mut store = Store::in_memory();
        let id = create(&mut store, 1, "Обед", &["а", "б", "а"]);
        store.knock_out(1, item(&store, id, 0)).unwrap();
        store.knock_out(1, item(&store, id, 0)).unwrap(); // повтор ничего не меняет
        assert_eq!(left(&store, id), ["б", "а"]);
        store.knock_out(1, item(&store, id, 1)).unwrap();
        store.knock_out(1, item(&store, id, 2)).unwrap();
        assert!(left(&store, id).is_empty());
        store.knock_out(1, item(&store, id, 1)).unwrap(); // новый круг
        assert_eq!(left(&store, id), ["а", "а"]);
        store.reset(1, id).unwrap();
        assert_eq!(left(&store, id), ["а", "б", "а"]);
    }

    #[test]
    fn order_of_leaving() {
        let mut store = Store::in_memory();
        let id = create(&mut store, 1, "Обед", &["а", "б", "в", "г"]);
        let order = |store: &Store| -> String {
            let list = store.list(1, id).unwrap().unwrap();
            list.by_round().iter().map(|i| i.text.as_str()).collect()
        };
        for index in [2, 0, 2] {
            store.knock_out(1, item(&store, id, index)).unwrap();
        }
        assert_eq!(order(&store), "бгва");
        // Правка порядок выпадения не сбивает.
        store
            .save(1, &draft("Обед", &["а", "д", "в", "б"]))
            .unwrap();
        assert_eq!(order(&store), "дбва");
        store.reset(1, id).unwrap();
        assert_eq!(order(&store), "адвб");
    }

    #[test]
    fn strangers_cannot_touch_list() {
        let mut store = Store::in_memory();
        let id = create(&mut store, 1, "Обед", &["а", "б"]);
        let first = item(&store, id, 0);
        assert!(store.list(2, id).unwrap().is_none());
        assert!(store.lists(2).unwrap().is_empty());
        store.knock_out(2, first).unwrap();
        store.set_knockout(2, id, true).unwrap();
        store.delete(2, id).unwrap();
        store.start_editing(2, id).unwrap();
        create(&mut store, 2, "Чужой", &["в", "г"]);
        assert_eq!(left(&store, id), ["а", "б"]);
        assert!(!store.list(1, id).unwrap().unwrap().knockout);
        store.knock_out(1, first).unwrap();
        store.reset(2, id).unwrap();
        assert_eq!(left(&store, id), ["б"]);
    }

    #[test]
    fn editing_renames_and_keeps_round() {
        let mut store = Store::in_memory();
        let id = create(&mut store, 1, "Обед", &["а", "б"]);
        create(&mut store, 1, "Ужин", &["а", "б"]);
        store.knock_out(1, item(&store, id, 0)).unwrap();
        store.start_editing(1, id).unwrap();
        let taken = store.save(1, &draft("ужин", &["а", "в"])).unwrap();
        assert!(matches!(taken, Saved::NameTaken));
        let saved = store.save(1, &draft("Кафе", &["в", "а"])).unwrap();
        assert!(matches!(saved, Saved::Created(same) if same == id));
        assert_eq!(left(&store, id), ["в"]);
        assert_eq!(store.lists(1).unwrap().len(), 2);
        // Правка закончилась, дальше создаётся новый список.
        assert_ne!(create(&mut store, 1, "Новый", &["а", "б"]), id);
    }

    #[test]
    fn same_name_replaces_and_returns_old() {
        let mut store = Store::in_memory();
        let id = create(&mut store, 1, "Обед", &["а", "б"]);
        match store.save(1, &draft("ОБЕД", &["в", "г"])).unwrap() {
            Saved::Replaced(same, old) => {
                assert_eq!(same, id);
                assert_eq!(old.items[0].text, "а");
            }
            _ => panic!(),
        }
        assert_eq!(left(&store, id), ["в", "г"]);
    }

    #[test]
    fn limit_and_delete() {
        let mut store = Store::in_memory();
        let first = create(&mut store, 1, "0", &["а", "б"]);
        for i in 1..MAX_LISTS {
            create(&mut store, 1, &i.to_string(), &["а", "б"]);
        }
        let extra = draft("ещё", &["а", "б"]);
        assert!(matches!(store.save(1, &extra).unwrap(), Saved::TooMany));
        store.start_editing(1, first).unwrap();
        store.delete(1, first).unwrap();
        assert!(create(&mut store, 1, "ещё", &["а", "б"]) > first);
    }

    #[test]
    fn survives_reopening() {
        let path = std::env::temp_dir().join(format!("na-avos-{}.db", std::process::id()));
        let id = create(&mut Store::open(&path).unwrap(), 1, "Обед", &["а", "б"]);
        assert_eq!(left(&Store::open(&path).unwrap(), id), ["а", "б"]);
        std::fs::remove_file(path).unwrap();
    }
}
