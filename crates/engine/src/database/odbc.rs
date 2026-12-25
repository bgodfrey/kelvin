// Port of KiCad 10.0.8 common/database/database_connection.cpp, the nanodbc calls: `connection`, `catalog::find_tables`,
// `catalog::find_columns`, `statement`, `result` and `get_info`.
// Forced by ODBC: the ODBC manager of the platform is loaded at run time and called through hand-written declarations of
// the functions that nanodbc uses (with its Unicode option on, as KiCad builds it: the wide calls). The manager is
// `odbc32.dll` on Windows and unixODBC on Linux and macOS (two bytes per character, the same library names as the KiCad
// packages), or iODBC where unixODBC is absent (four bytes per character: nanodbc defines
// `NANODBC_USE_IODBC_WIDE_STRINGS` there and its strings are UTF-32). Kelvin writes no data source and changes no ODBC
// setting.
// Forced by the drivers: the Microsoft Access text driver stops the process when two threads use it at the same time, so
// one lock covers every call of the manager.

use std::collections::BTreeMap;

pub type Row = BTreeMap<String, String>;

pub use manager::OdbcBackend;

#[cfg(all(test, windows))]
pub use manager::create_database_file;

mod manager {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, MutexGuard, OnceLock};

    use super::Row;
    use crate::database::format_double;
    use crate::io_error::IoError;

    type Handle = *mut c_void;

    static MANAGER: Mutex<()> = Mutex::new(());
    static UNIT: AtomicUsize = AtomicUsize::new(2);

    fn locked() -> MutexGuard<'static, ()> {
        MANAGER.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    const SQL_HANDLE_ENV: i16 = 1;
    const SQL_HANDLE_DBC: i16 = 2;
    const SQL_HANDLE_STMT: i16 = 3;
    const SQL_SUCCESS: i16 = 0;
    const SQL_SUCCESS_WITH_INFO: i16 = 1;
    const SQL_NO_DATA: i16 = 100;
    const SQL_NTS: i16 = -3;
    const SQL_NTSL: i32 = -3;
    const SQL_NULL_DATA: isize = -1;
    const SQL_C_CHAR: i16 = 1;
    const SQL_C_LONG: i16 = 4;
    const SQL_C_DOUBLE: i16 = 8;
    const SQL_C_WCHAR: i16 = -8;
    const SQL_VARCHAR: i16 = 12;
    const SQL_WVARCHAR: i16 = -9;
    const SQL_PARAM_INPUT: i16 = 1;
    const SQL_ATTR_ODBC_VERSION: i32 = 200;
    const SQL_ATTR_LOGIN_TIMEOUT: i32 = 103;
    const SQL_OV_ODBC3: usize = 3;
    const SQL_DRIVER_NOPROMPT: u16 = 0;
    const SQL_IDENTIFIER_QUOTE_CHAR: u16 = 29;

    #[cfg(windows)]
    const LIBRARIES: &[&str] = &["odbc32.dll"];
    #[cfg(target_os = "macos")]
    const LIBRARIES: &[&str] = &[
        "libodbc.2.dylib",
        "libodbc.dylib",
        "/opt/homebrew/lib/libodbc.2.dylib",
        "/usr/local/lib/libodbc.2.dylib",
        "libiodbc.2.dylib",
        "libiodbc.dylib",
        "/opt/homebrew/opt/libiodbc/lib/libiodbc.2.dylib",
        "/usr/local/opt/libiodbc/lib/libiodbc.2.dylib",
    ];
    #[cfg(all(unix, not(target_os = "macos")))]
    const LIBRARIES: &[&str] = &["libodbc.so.2", "libodbc.so.1", "libodbc.so", "libiodbc.so.2", "libiodbc.so"];

    macro_rules! odbc_api {
        ($(fn $name:ident($($argument:ident: $kind:ty),*) -> $result:ty;)*) => {
            #[allow(non_snake_case)]
            struct Api {
                _library: libloading::Library,
                $($name: unsafe extern "system" fn($($kind),*) -> $result,)*
            }

            impl Api {
                #[allow(non_snake_case)]
                fn open(library: libloading::Library) -> Result<Api, IoError> {
                    $(let $name = *unsafe { library.get::<unsafe extern "system" fn($($kind),*) -> $result>(concat!(stringify!($name), "\0").as_bytes()) }
                        .map_err(|error| IoError::new(format!("The ODBC manager lacks {}: {error}", stringify!($name))))?;)*
                    Ok(Api { $($name,)* _library: library })
                }
            }

            $(
                #[allow(non_snake_case)]
                unsafe fn $name($($argument: $kind),*) -> $result {
                    unsafe { (api().$name)($($argument),*) }
                }
            )*
        };
    }

    odbc_api! {
        fn SQLAllocHandle(handle_type: i16, input: Handle, output: *mut Handle) -> i16;
        fn SQLFreeHandle(handle_type: i16, handle: Handle) -> i16;
        fn SQLSetEnvAttr(env: Handle, attribute: i32, value: *mut c_void, length: i32) -> i16;
        fn SQLSetConnectAttrW(dbc: Handle, attribute: i32, value: *mut c_void, length: i32) -> i16;
        fn SQLDriverConnectW(dbc: Handle, window: *mut c_void, input: *const u8, input_length: i16, output: *mut u8, output_max: i16, output_length: *mut i16, completion: u16) -> i16;
        fn SQLConnectW(dbc: Handle, dsn: *const u8, dsn_length: i16, user: *const u8, user_length: i16, password: *const u8, password_length: i16) -> i16;
        fn SQLDisconnect(dbc: Handle) -> i16;
        fn SQLExecDirectW(statement: Handle, text: *const u8, length: i32) -> i16;
        fn SQLPrepareW(statement: Handle, text: *const u8, length: i32) -> i16;
        fn SQLExecute(statement: Handle) -> i16;
        fn SQLDescribeParam(statement: Handle, number: u16, data_type: *mut i16, size: *mut usize, decimals: *mut i16, nullable: *mut i16) -> i16;
        fn SQLBindParameter(statement: Handle, number: u16, io_type: i16, c_type: i16, sql_type: i16, column_size: usize, decimals: i16, value: *mut c_void, buffer_length: isize, indicator: *mut isize) -> i16;
        fn SQLFetch(statement: Handle) -> i16;
        fn SQLNumResultCols(statement: Handle, count: *mut i16) -> i16;
        fn SQLDescribeColW(statement: Handle, column: u16, name: *mut u8, name_max: i16, name_length: *mut i16, data_type: *mut i16, column_size: *mut usize, decimals: *mut i16, nullable: *mut i16) -> i16;
        fn SQLGetData(statement: Handle, column: u16, c_type: i16, value: *mut c_void, buffer_length: isize, indicator: *mut isize) -> i16;
        fn SQLTablesW(statement: Handle, catalog: *const u8, catalog_length: i16, schema: *const u8, schema_length: i16, table: *const u8, table_length: i16, kind: *const u8, kind_length: i16) -> i16;
        fn SQLColumnsW(statement: Handle, catalog: *const u8, catalog_length: i16, schema: *const u8, schema_length: i16, table: *const u8, table_length: i16, column: *const u8, column_length: i16) -> i16;
        fn SQLGetInfoW(dbc: Handle, info_type: u16, value: *mut c_void, buffer_length: i16, length: *mut i16) -> i16;
        fn SQLGetDiagRecW(handle_type: i16, handle: Handle, record: i16, state: *mut u8, native: *mut i32, message: *mut u8, message_max: i16, message_length: *mut i16) -> i16;
    }

    static API: OnceLock<Result<Api, IoError>> = OnceLock::new();

    fn load() -> Result<Api, IoError> {
        let mut failures = Vec::new();
        for name in LIBRARIES {
            #[cfg(windows)]
            let opened = unsafe { libloading::os::windows::Library::load_with_flags(name, 0x0000_0800).map(libloading::Library::from) };
            #[cfg(not(windows))]
            let opened = unsafe { libloading::Library::new(name) };
            match opened {
                Ok(library) => {
                    UNIT.store(if name.contains("iodbc") { 4 } else { 2 }, Ordering::Relaxed);
                    return Api::open(library);
                }
                Err(error) => failures.push(format!("{name}: {error}")),
            }
        }
        Err(IoError::new(format!("No ODBC manager was found ({}). Install unixODBC or iODBC to use an ODBC data source", failures.join("; "))))
    }

    fn manager() -> Result<&'static Api, IoError> {
        API.get_or_init(load).as_ref().map_err(IoError::clone)
    }

    fn api() -> &'static Api {
        manager().expect("a handle exists only after the manager loaded")
    }

    #[cfg(all(test, windows))]
    #[link(name = "odbccp32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn SQLConfigDataSourceW(window: *mut c_void, request: u16, driver: *const u8, attributes: *const u8) -> i32;
    }

    #[cfg(all(test, windows))]
    pub fn create_database_file(driver: &str, attribute: &str) -> bool {
        let _lock = locked();
        let mut bytes = encode(attribute, unit());
        bytes.extend([0; 4]);
        let attributes = Text::from_bytes(&bytes);
        unsafe { SQLConfigDataSourceW(null_mut(), 1, wide(driver).as_ptr(), attributes.as_ptr()) != 0 }
    }

    fn unit() -> usize {
        UNIT.load(Ordering::Relaxed)
    }

    struct Text {
        words: Vec<u32>,
    }

    impl Text {
        fn zeroed(characters: usize) -> Text {
            Text { words: vec![0; (characters * unit()).div_ceil(4)] }
        }

        fn from_bytes(bytes: &[u8]) -> Text {
            let mut words = vec![0u32; bytes.len().div_ceil(4)];
            for (word, chunk) in words.iter_mut().zip(bytes.chunks(4)) {
                let mut padded = [0u8; 4];
                padded[..chunk.len()].copy_from_slice(chunk);
                *word = u32::from_ne_bytes(padded);
            }
            Text { words }
        }

        fn as_ptr(&self) -> *const u8 {
            self.words.as_ptr().cast()
        }

        fn as_mut_ptr(&mut self) -> *mut u8 {
            self.words.as_mut_ptr().cast()
        }

        fn characters(&self) -> usize {
            self.words.len() * 4 / unit()
        }

        fn bytes(&self, characters: usize) -> Vec<u8> {
            let all: Vec<u8> = self.words.iter().flat_map(|word| word.to_ne_bytes()).collect();
            all[..(characters * unit()).min(all.len())].to_vec()
        }
    }

    fn encode(text: &str, unit: usize) -> Vec<u8> {
        if unit == 4 {
            text.chars().flat_map(|character| (character as u32).to_ne_bytes()).collect()
        } else {
            text.encode_utf16().flat_map(u16::to_ne_bytes).collect()
        }
    }

    fn decode(bytes: &[u8], unit: usize) -> String {
        if unit == 4 {
            bytes.as_chunks().0.iter().map(|&unit| char::from_u32(u32::from_ne_bytes(unit)).unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
        } else {
            let units: Vec<u16> = bytes.as_chunks().0.iter().map(|&unit| u16::from_ne_bytes(unit)).collect();
            String::from_utf16_lossy(&units)
        }
    }

    fn wide(text: &str) -> Text {
        let mut bytes = encode(text, unit());
        bytes.resize(bytes.len() + unit(), 0);
        Text::from_bytes(&bytes)
    }

    fn succeeded(code: i16) -> bool {
        code == SQL_SUCCESS || code == SQL_SUCCESS_WITH_INFO
    }

    fn diagnostics(handle_type: i16, handle: Handle) -> IoError {
        let mut messages = Vec::new();
        for record in 1..=8 {
            let mut state = Text::zeroed(6);
            let mut native = 0i32;
            let mut message = Text::zeroed(1024);
            let mut length = 0i16;
            let code = unsafe { SQLGetDiagRecW(handle_type, handle, record, state.as_mut_ptr(), &raw mut native, message.as_mut_ptr(), message.characters() as i16, &raw mut length) };
            if !succeeded(code) {
                break;
            }
            messages.push(decode(&message.bytes((length.max(0) as usize).min(message.characters() - 1)), unit()));
        }
        if messages.is_empty() { IoError::new("The ODBC manager gave no message") } else { IoError::new(messages.join("; ")) }
    }

    fn check(code: i16, handle_type: i16, handle: Handle) -> Result<(), IoError> {
        if succeeded(code) { Ok(()) } else { Err(diagnostics(handle_type, handle)) }
    }

    struct Statement {
        handle: Handle,
    }

    impl Drop for Statement {
        fn drop(&mut self) {
            unsafe { SQLFreeHandle(SQL_HANDLE_STMT, self.handle) };
        }
    }

    impl Statement {
        fn new(dbc: Handle) -> Result<Statement, IoError> {
            let mut handle = null_mut();
            check(unsafe { SQLAllocHandle(SQL_HANDLE_STMT, dbc, &raw mut handle) }, SQL_HANDLE_DBC, dbc)?;
            Ok(Statement { handle })
        }

        fn checked(&self, code: i16) -> Result<(), IoError> {
            check(code, SQL_HANDLE_STMT, self.handle)
        }

        fn fetch(&self) -> Result<bool, IoError> {
            let code = unsafe { SQLFetch(self.handle) };
            if code == SQL_NO_DATA {
                return Ok(false);
            }
            self.checked(code)?;
            Ok(true)
        }

        fn columns(&self) -> Result<Vec<(String, i16)>, IoError> {
            let mut count = 0i16;
            self.checked(unsafe { SQLNumResultCols(self.handle, &raw mut count) })?;
            let mut columns = Vec::new();
            for column in 1..=count.max(0) as u16 {
                let mut name = Text::zeroed(256);
                let (mut length, mut data_type, mut size, mut decimals, mut nullable) = (0i16, 0i16, 0usize, 0i16, 0i16);
                self.checked(unsafe { SQLDescribeColW(self.handle, column, name.as_mut_ptr(), name.characters() as i16, &raw mut length, &raw mut data_type, &raw mut size, &raw mut decimals, &raw mut nullable) })?;
                columns.push((decode(&name.bytes((length.max(0) as usize).min(name.characters() - 1)), unit()), data_type));
            }
            Ok(columns)
        }

        fn text(&self, column: u16) -> Result<Option<String>, IoError> {
            let mut collected: Vec<u8> = Vec::new();
            loop {
                let mut buffer = Text::zeroed(2048);
                let mut indicator = 0isize;
                let code = unsafe { SQLGetData(self.handle, column, SQL_C_WCHAR, buffer.as_mut_ptr().cast(), (buffer.characters() * unit()) as isize, &raw mut indicator) };
                if code == SQL_NO_DATA {
                    break;
                }
                self.checked(code)?;
                if indicator == SQL_NULL_DATA {
                    return Ok(if collected.is_empty() { None } else { Some(decode(&collected, unit())) });
                }
                let capacity = buffer.characters() - 1;
                let available = if indicator < 0 || indicator as usize / unit() > capacity { capacity } else { indicator as usize / unit() };
                collected.extend(buffer.bytes(available));
                if code != SQL_SUCCESS_WITH_INFO {
                    break;
                }
            }
            Ok(Some(decode(&collected, unit())))
        }

        fn double(&self, column: u16) -> Result<Option<f64>, IoError> {
            let mut value = 0f64;
            let mut indicator = 0isize;
            self.checked(unsafe { SQLGetData(self.handle, column, SQL_C_DOUBLE, (&raw mut value).cast(), 8, &raw mut indicator) })?;
            Ok((indicator != SQL_NULL_DATA).then_some(value))
        }

        fn integer(&self, column: u16) -> Result<i32, IoError> {
            let mut value = 0i32;
            let mut indicator = 0isize;
            self.checked(unsafe { SQLGetData(self.handle, column, SQL_C_LONG, (&raw mut value).cast(), 4, &raw mut indicator) })?;
            Ok(value)
        }

        fn rows(&self) -> Result<Vec<Row>, IoError> {
            let columns = self.columns()?;
            let mut rows = Vec::new();
            while self.fetch()? {
                let mut row = Row::new();
                for (index, (name, data_type)) in columns.iter().enumerate() {
                    let column = index as u16 + 1;
                    let value = if matches!(data_type, 8 | 6 | 7 | 3 | 2) {
                        self.double(column)?.map(format_double).unwrap_or_default()
                    } else {
                        self.text(column)?.unwrap_or_default()
                    };
                    row.insert(name.clone(), value);
                }
                rows.push(row);
            }
            Ok(rows)
        }
    }

    pub struct OdbcBackend {
        env: Handle,
        dbc: Handle,
    }

    unsafe impl Send for OdbcBackend {}

    impl std::fmt::Debug for OdbcBackend {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("OdbcBackend")
        }
    }

    impl Drop for OdbcBackend {
        fn drop(&mut self) {
            let _lock = locked();
            unsafe {
                SQLDisconnect(self.dbc);
                SQLFreeHandle(SQL_HANDLE_DBC, self.dbc);
                SQLFreeHandle(SQL_HANDLE_ENV, self.env);
            }
        }
    }

    impl OdbcBackend {
        pub fn connect(connection_string: &str, dsn: &str, user: &str, password: &str, timeout: i32) -> Result<OdbcBackend, IoError> {
            manager()?;
            let _lock = locked();
            let mut env = null_mut();
            let code = unsafe { SQLAllocHandle(SQL_HANDLE_ENV, null_mut(), &raw mut env) };
            if !succeeded(code) {
                return Err(IoError::new("The ODBC manager did not allocate an environment"));
            }
            if let Err(message) = check(unsafe { SQLSetEnvAttr(env, SQL_ATTR_ODBC_VERSION, SQL_OV_ODBC3 as *mut c_void, 0) }, SQL_HANDLE_ENV, env) {
                unsafe { SQLFreeHandle(SQL_HANDLE_ENV, env) };
                return Err(message);
            }
            let mut dbc = null_mut();
            if let Err(message) = check(unsafe { SQLAllocHandle(SQL_HANDLE_DBC, env, &raw mut dbc) }, SQL_HANDLE_ENV, env) {
                unsafe { SQLFreeHandle(SQL_HANDLE_ENV, env) };
                return Err(message);
            }
            if timeout > 0 {
                unsafe { SQLSetConnectAttrW(dbc, SQL_ATTR_LOGIN_TIMEOUT, timeout as usize as *mut c_void, 0) };
            }
            let code = if connection_string.is_empty() {
                let (dsn, user, password) = (wide(dsn), wide(user), wide(password));
                unsafe { SQLConnectW(dbc, dsn.as_ptr(), SQL_NTS, user.as_ptr(), SQL_NTS, password.as_ptr(), SQL_NTS) }
            } else {
                let text = wide(connection_string);
                let mut output = Text::zeroed(1024);
                let mut length = 0i16;
                unsafe { SQLDriverConnectW(dbc, null_mut(), text.as_ptr(), SQL_NTS, output.as_mut_ptr(), output.characters() as i16, &raw mut length, SQL_DRIVER_NOPROMPT) }
            };
            if let Err(message) = check(code, SQL_HANDLE_DBC, dbc) {
                unsafe {
                    SQLFreeHandle(SQL_HANDLE_DBC, dbc);
                    SQLFreeHandle(SQL_HANDLE_ENV, env);
                }
                return Err(message);
            }
            let backend = OdbcBackend { env, dbc };
            Ok(backend)
        }

        pub fn find_table(&self, table: &str) -> Result<Option<(String, String)>, IoError> {
            let _lock = locked();
            let statement = Statement::new(self.dbc)?;
            let table = wide(table);
            statement.checked(unsafe { SQLTablesW(statement.handle, null(), 0, null(), 0, table.as_ptr(), SQL_NTS, null(), 0) })?;
            if !statement.fetch()? {
                return Ok(None);
            }
            let name = statement.text(3)?.unwrap_or_default();
            let kind = statement.text(4)?.unwrap_or_default();
            Ok(Some((name, kind)))
        }

        pub fn columns(&self, table: &str) -> Result<Vec<(String, i32)>, IoError> {
            let _lock = locked();
            let statement = Statement::new(self.dbc)?;
            let table = wide(table);
            statement.checked(unsafe { SQLColumnsW(statement.handle, null(), 0, null(), 0, table.as_ptr(), SQL_NTS, null(), 0) })?;
            let mut columns = Vec::new();
            while statement.fetch()? {
                columns.push((statement.text(4)?.unwrap_or_default(), statement.integer(5)?));
            }
            Ok(columns)
        }

        #[cfg(test)]
        pub fn execute(&self, query: &str) -> Result<(), IoError> {
            let _lock = locked();
            let statement = Statement::new(self.dbc)?;
            let text = wide(query);
            statement.checked(unsafe { SQLExecDirectW(statement.handle, text.as_ptr(), SQL_NTSL) })
        }

        pub fn quote_char(&self) -> Option<char> {
            let mut buffer = Text::zeroed(16);
            let mut length = 0i16;
            let code = unsafe { SQLGetInfoW(self.dbc, SQL_IDENTIFIER_QUOTE_CHAR, buffer.as_mut_ptr().cast(), (buffer.characters() * unit()) as i16, &raw mut length) };
            if !succeeded(code) || length <= 0 {
                return None;
            }
            decode(&buffer.bytes((length as usize / unit()).min(buffer.characters())), unit()).chars().next().filter(|quote| !quote.is_whitespace())
        }

        pub fn query(&self, query: &str, parameter: Option<&str>) -> Result<Vec<Row>, IoError> {
            let _lock = locked();
            let statement = Statement::new(self.dbc)?;
            let text = wide(query);
            match parameter {
                None => statement.checked(unsafe { SQLExecDirectW(statement.handle, text.as_ptr(), SQL_NTSL) })?,
                Some(value) => {
                    statement.checked(unsafe { SQLPrepareW(statement.handle, text.as_ptr(), SQL_NTSL) })?;
                    let ascii = value.is_ascii();
                    let mut bytes: Vec<u8> = if ascii { value.as_bytes().to_vec() } else { encode(value, unit()) };
                    let mut indicator = bytes.len() as isize;
                    let (mut described_type, mut described_size, mut described_scale, mut nullable) = (0i16, 0usize, 0i16, 0i16);
                    let described = succeeded(unsafe { SQLDescribeParam(statement.handle, 1, &raw mut described_type, &raw mut described_size, &raw mut described_scale, &raw mut nullable) });
                    let (c_type, sql_type, size, scale) = match (ascii, described) {
                        (true, true) => (SQL_C_CHAR, described_type, described_size, described_scale),
                        (true, false) => (SQL_C_CHAR, SQL_VARCHAR, bytes.len().max(1), 0),
                        (false, _) => (SQL_C_WCHAR, SQL_WVARCHAR, 255 * unit(), 0),
                    };
                    statement.checked(unsafe { SQLBindParameter(statement.handle, 1, SQL_PARAM_INPUT, c_type, sql_type, size, scale, bytes.as_mut_ptr().cast(), bytes.len() as isize, &raw mut indicator) })?;
                    statement.checked(unsafe { SQLExecute(statement.handle) })?;
                }
            }
            statement.rows()
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{decode, encode};

        #[test]
        fn text_round_trips_in_two_and_four_byte_characters() {
            for text in ["R-1 10k", "Wid\u{e9}rstand", "CAP CER 0402 \u{1F600}"] {
                for unit in [2, 4] {
                    assert_eq!(decode(&encode(text, unit), unit), text);
                }
            }
            assert_eq!(encode("a\u{1F600}", 2).len(), 6);
            assert_eq!(encode("a\u{1F600}", 4).len(), 8);
        }
    }
}
