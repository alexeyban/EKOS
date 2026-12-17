//! RFC 0321 — T-SQL scripts and routines, deterministically and in process.
//!
//! [`script`] splits a file into batches the way `sqlcmd` reads it (`GO` lines). [`parse`] reads
//! each `CREATE [OR ALTER] PROCEDURE | FUNCTION | TRIGGER` into RFC 0163's `ProcedureIr`, so T-SQL
//! routines become the same `Procedure` / `ProcedureStatement` objects PL/pgSQL (RFC 0163) and
//! PL/SQL (RFC 0210) routines do. **No LLM anywhere in this crate**: fidelity is computed from the
//! IR, and an IR a model filled in cannot be checked against.
pub mod ddl;
pub mod lex;
pub mod parse;
pub mod script;

pub use parse::{
    Piece, Routine, ScriptRoutines, TriggerSpec, batch_sql, read_routine, read_script,
};
pub use script::{Batch, Range, Script};
