//! RFC 0323 — MySQL and MariaDB scripts, DDL and stored programs, deterministically and in
//! process.
//!
//! [`lex`] tokenises MySQL text (backticks, backslash escapes, `#` and `-- ` comments, executable
//! comments `/*!50100 … */`). [`script`] splits a file into statements the way the `mysql` client
//! does (`DELIMITER`). [`ddl`] rewrites the DDL forms `sqlparser`'s `MySqlDialect` lacks, line by
//! line, and reads what a `CREATE TABLE` states beyond its AST (engine, character sets, `ENUM`
//! values, `COMMENT`s). [`parse`] reads procedures, functions, triggers and events into RFC 0163's
//! `ProcedureIr`, so MySQL routines become the same `Procedure` / `ProcedureStatement` objects
//! PL/pgSQL, PL/SQL and T-SQL routines do. **No LLM anywhere in this crate**: fidelity is computed
//! from the IR.
pub mod ddl;
pub mod lex;
pub mod parse;
pub mod script;

pub use lex::Flavor;
pub use parse::{
    EventSpec, LANGUAGE, Routine, RoutineKind, ScriptRoutines, TriggerSpec, defines_routine,
    read_routine, read_script,
};
pub use script::{Script, Unit};
