pub mod connection;
pub mod lib_settings;
mod odbc;
pub mod permission;
pub mod sch_io_database;
#[cfg(test)]
mod tests;
#[cfg(all(test, windows))]
mod tests_odbc;
#[cfg(test)]
mod tests_odbc_files;


pub(crate) use connection::format_double;

