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

/// A warning of `priory check`: its problem, its code when it has one, and the reason a factory
/// gave when it acknowledged it.
#[derive(Debug)]
pub struct Warning {
    pub problem: Problem,
    pub code: Option<WarningCode>,
    pub acknowledged: Option<String>,
}

impl From<Problem> for Warning {
    fn from(problem: Problem) -> Self {
        Warning {
            problem,
            code: None,
            acknowledged: None,
        }
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            Some(code) => write!(f, "warning[{code}]: {}", self.problem)?,
            None => write!(f, "warning: {}", self.problem)?,
        }
        match &self.acknowledged {
            Some(reason) => write!(f, " (acknowledged: {reason})"),
            None => Ok(()),
        }
    }
}
