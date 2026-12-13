//! Minimal read access to SQLite files through the `winsqlite3.dll` that ships with Windows 10 and later.
//!
//! Loading the system library at run time adds no dependency and no binary size, and it needs no C
//! compiler in the build. Only what the importer uses is bound: open, run one query, read text and
//! integer columns.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::sync::LazyLock;

extern "system" {
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

const OK: c_int = 0;
const ROW: c_int = 100;
const DONE: c_int = 101;
const OPEN_READONLY: c_int = 0x1;
#[cfg(test)]
const OPEN_READWRITE: c_int = 0x2;
#[cfg(test)]
const OPEN_CREATE: c_int = 0x4;

type OpenV2 = unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type CloseV2 = unsafe extern "C" fn(*mut c_void) -> c_int;
type PrepareV2 = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int;
type Step = unsafe extern "C" fn(*mut c_void) -> c_int;
type Finalize = unsafe extern "C" fn(*mut c_void) -> c_int;
type ColumnText = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;
type ColumnInt64 = unsafe extern "C" fn(*mut c_void, c_int) -> i64;
type Errmsg = unsafe extern "C" fn(*mut c_void) -> *const c_char;

struct Api {
    open_v2: OpenV2,
    close_v2: CloseV2,
    prepare_v2: PrepareV2,
    step: Step,
    finalize: Finalize,
    column_text: ColumnText,
    column_int64: ColumnInt64,
    errmsg: Errmsg,
}

static API: LazyLock<Result<Api, String>> = LazyLock::new(load);

fn api() -> Result<&'static Api, String> {
    API.as_ref().map_err(Clone::clone)
}

fn load() -> Result<Api, String> {
    // SAFETY: plain Win32 loader calls with NUL-terminated names; each symbol is cast to the
    // documented signature of the SQLite C API function of the same name.
    unsafe {
        let lib = LoadLibraryA(c"winsqlite3.dll".as_ptr());
        if lib.is_null() {
            return Err("winsqlite3.dll is not available on this PC".into());
        }
        let sym = |name: &CStr| -> Result<*mut c_void, String> {
            let p = GetProcAddress(lib, name.as_ptr());
            if p.is_null() { Err(format!("winsqlite3.dll lacks {}", name.to_string_lossy())) } else { Ok(p) }
        };
        Ok(Api {
            open_v2: std::mem::transmute::<*mut c_void, OpenV2>(sym(c"sqlite3_open_v2")?),
            close_v2: std::mem::transmute::<*mut c_void, CloseV2>(sym(c"sqlite3_close_v2")?),
            prepare_v2: std::mem::transmute::<*mut c_void, PrepareV2>(sym(c"sqlite3_prepare_v2")?),
            step: std::mem::transmute::<*mut c_void, Step>(sym(c"sqlite3_step")?),
            finalize: std::mem::transmute::<*mut c_void, Finalize>(sym(c"sqlite3_finalize")?),
            column_text: std::mem::transmute::<*mut c_void, ColumnText>(sym(c"sqlite3_column_text")?),
            column_int64: std::mem::transmute::<*mut c_void, ColumnInt64>(sym(c"sqlite3_column_int64")?),
            errmsg: std::mem::transmute::<*mut c_void, Errmsg>(sym(c"sqlite3_errmsg")?),
        })
    }
}

pub struct Db {
    api: &'static Api,
    handle: *mut c_void,
}

/// The current row of a running query.
pub struct Row {
    api: &'static Api,
    stmt: *mut c_void,
}

impl Row {
    pub fn text(&self, col: i32) -> String {
        // SAFETY: the statement is positioned on a row; SQLite returns NULL or a NUL-terminated
        // UTF-8 string that stays valid until the next step.
        unsafe {
            let p = (self.api.column_text)(self.stmt, col);
            if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
        }
    }

    pub fn int(&self, col: i32) -> i64 {
        // SAFETY: see `text`.
        unsafe { (self.api.column_int64)(self.stmt, col) }
    }
}

impl Db {
    /// Opens an existing database file read-only.
    pub fn open_readonly(path: &Path) -> Result<Db, String> {
        Db::open(path, OPEN_READONLY)
    }

    /// Creates or opens a database for writing. Only fixtures in tests need this.
    #[cfg(test)]
    pub fn create(path: &Path) -> Result<Db, String> {
        Db::open(path, OPEN_READWRITE | OPEN_CREATE)
    }

    fn open(path: &Path, flags: c_int) -> Result<Db, String> {
        let api = api()?;
        let file = CString::new(path.to_string_lossy().as_bytes()).map_err(|_| "path contains a NUL byte".to_string())?;
        let mut handle: *mut c_void = std::ptr::null_mut();
        // SAFETY: `file` is NUL-terminated UTF-8 and `handle` is a valid out pointer.
        let rc = unsafe { (api.open_v2)(file.as_ptr(), &mut handle, flags, std::ptr::null()) };
        let db = Db { api, handle };
        if rc != OK {
            return Err(db.error("cannot open the database"));
        }
        Ok(db)
    }

    fn error(&self, what: &str) -> String {
        if self.handle.is_null() {
            return what.to_string();
        }
        // SAFETY: the handle is open; errmsg returns a NUL-terminated string owned by SQLite.
        let msg = unsafe { CStr::from_ptr((self.api.errmsg)(self.handle)).to_string_lossy().into_owned() };
        format!("{what}: {msg}")
    }

    /// Runs one statement and calls `each` for every row it returns.
    pub fn query(&self, sql: &str, mut each: impl FnMut(&Row)) -> Result<(), String> {
        let text = CString::new(sql).map_err(|_| "query contains a NUL byte".to_string())?;
        let mut stmt: *mut c_void = std::ptr::null_mut();
        // SAFETY: valid handle, NUL-terminated SQL, valid out pointers.
        let rc = unsafe { (self.api.prepare_v2)(self.handle, text.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) };
        if rc != OK || stmt.is_null() {
            return Err(self.error("cannot prepare the query"));
        }
        let row = Row { api: self.api, stmt };
        let result = loop {
            // SAFETY: `stmt` is a prepared statement until finalized below.
            match unsafe { (self.api.step)(stmt) } {
                ROW => each(&row),
                DONE => break Ok(()),
                _ => break Err(self.error("cannot read the database")),
            }
        };
        // SAFETY: finalizes the statement exactly once.
        unsafe { (self.api.finalize)(stmt) };
        result
    }

    /// Runs statements that return no rows, one at a time.
    #[cfg(test)]
    pub fn exec(&self, sql: &str) -> Result<(), String> {
        for part in sql.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            self.query(part, |_| {})?;
        }
        Ok(())
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: closes the handle exactly once.
            unsafe { (self.api.close_v2)(self.handle) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_and_reads_back_rows() {
        let dir = std::env::temp_dir().join(format!("sprig-sqlite-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.db");
        {
            let db = Db::create(&file).unwrap();
            db.exec("create table t(a text, b integer); insert into t values('héllo', 42); insert into t values(null, 7)").unwrap();
        }
        let db = Db::open_readonly(&file).unwrap();
        let mut rows = Vec::new();
        db.query("select a, b from t order by b desc", |r| rows.push((r.text(0), r.int(1)))).unwrap();
        assert_eq!(rows, vec![("héllo".to_string(), 42), (String::new(), 7)]);
        assert!(db.query("select * from missing", |_| {}).is_err());
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
