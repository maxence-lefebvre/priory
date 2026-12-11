//! The warnings `priory check` prints, and the codes a factory file may acknowledge.

use crate::factory::Problem;
use std::fmt;

/// A warning a factory may acknowledge, next to the setting it is about. Errors have no code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarningCode {
    /// `[zones.green]` trusts any setter and a green task reaches an autonomous irreversible step.
    GreenTrustsAny,
}

impl WarningCode {
    pub fn as_str(self) -> &'static str {
        match self {
            WarningCode::GreenTrustsAny => "green-trusts-any",
        }
    }
}

impl fmt::Display for WarningCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether the factory acknowledged a warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Acknowledgement {
    /// Not acknowledged: every check prints it.
    Open,
    /// Acknowledged with this reason: only `--verbose` prints it.
    Kept(String),
    /// An acknowledgement whose warning no longer fires: only `--verbose` prints it, so the owner
    /// can remove the key.
    Stale,
}

/// A warning of `priory check`: its problem, its code when it has one, and whether the factory
/// acknowledged it.
#[derive(Debug)]
pub struct Warning {
    pub problem: Problem,
    pub code: Option<WarningCode>,
    pub acknowledgement: Acknowledgement,
}

impl Warning {
    /// Whether only `priory check --verbose` prints it.
    pub fn quiet(&self) -> bool {
        self.acknowledgement != Acknowledgement::Open
    }
}

impl From<Problem> for Warning {
    fn from(problem: Problem) -> Self {
        Warning {
            problem,
            code: None,
            acknowledgement: Acknowledgement::Open,
        }
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            Some(code) => write!(f, "warning[{code}]: {}", self.problem)?,
            None => write!(f, "warning: {}", self.problem)?,
        }
        match &self.acknowledgement {
            Acknowledgement::Kept(reason) => write!(f, " (acknowledged: {reason})"),
            Acknowledgement::Open | Acknowledgement::Stale => Ok(()),
        }
    }
}
