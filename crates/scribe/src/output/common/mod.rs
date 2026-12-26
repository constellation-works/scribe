//! Shared output primitives that the command renderers and the error path
//! build on, one concern per child module.

pub(crate) mod color;
pub(crate) mod console;
pub(crate) mod detail;
#[cfg(unix)]
pub(crate) mod hidden;
pub(crate) mod printable;
pub(crate) mod record;
pub(crate) mod replay;
pub(crate) mod table;
pub(crate) mod usage;
