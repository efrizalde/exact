//! A failure keeps its class from where it is found to the envelope (LLP 1172.025 A4): usage
//! exits 2, the environment 3, findings 1 and an internal defect 4.
use exact_diag::{ids, Applicability, Class, Diagnostic, Fix, Id, Severity};
use exact_op::Outcome;
use std::fmt;

/// A named qualification check failed: the built app, not the tool, is wrong. Pending a row in
/// the diagnostic table.
pub const CHECK_FAILED: Id = Id {
    name: "apple.check-failed",
    class: Class::Finding,
    severity: Severity::Error,
    title: "An Apple qualification check failed",
};

/// The machine lacks the SDK, a simulator runtime, or a tool that starts. Pending a row in the
/// diagnostic table.
pub const ENVIRONMENT: Id = Id {
    name: "apple.environment",
    class: Class::Environment,
    severity: Severity::Error,
    title: "The Apple SDK, a simulator runtime or a tool is unavailable",
};

#[derive(Debug)]
pub enum Failure {
    /// The operation was asked wrongly; the id is the CLI's usage row that fits.
    Usage(Id, String),
    /// The machine lacks what the operation needs.
    Environment(String),
    /// One failed check whose rerun command uses the caller's full invocation argv.
    Check(String),
    /// The operation ran and what it checked failed.
    Findings(Vec<Diagnostic>),
    /// Several independent refusals from one plan's admission.
    Admission(Vec<Diagnostic>),
    /// A defect in the tool or in the sources it builds.
    Internal(String),
    /// The compiler refused the app source for a resident product.
    Compile(Box<contract::CompileError>),
}

pub type Result<T> = std::result::Result<T, Failure>;

impl Failure {
    pub fn usage(id: Id, message: impl Into<String>) -> Self {
        Failure::Usage(id, message.into())
    }

    pub fn environment(message: impl Into<String>) -> Self {
        Failure::Environment(message.into())
    }

    /// One failed check whose rerun repeats the original invocation arguments.
    pub fn check(message: impl Into<String>) -> Self {
        Failure::Check(message.into())
    }

    /// One failed check, with the command that reruns it.
    pub fn finding(message: impl Into<String>, rerun: &[&str]) -> Self {
        Failure::Findings(vec![check_failed(message, rerun)])
    }

    pub fn compilation_refusals(errors: Vec<contract::CompileError>, rerun: &[&str]) -> Self {
        let findings = errors
            .into_iter()
            .map(|error| check_failed(format!("app compilation refused: {error}"), rerun))
            .collect();
        Failure::Admission(findings)
    }

    pub fn class(&self) -> Class {
        match self {
            Failure::Usage(..) => Class::Usage,
            Failure::Environment(_) => Class::Environment,
            Failure::Check(_) | Failure::Findings(_) | Failure::Admission(_) => Class::Finding,
            Failure::Internal(_) | Failure::Compile(_) => Class::Internal,
        }
    }

    /// The refused outcome, its records in this failure's class.
    pub fn outcome(self) -> Outcome {
        self.outcome_of(std::env::args().collect())
    }

    /// The same, of a command whose arguments are said as `argv`.
    pub fn outcome_of(self, argv: Vec<String>) -> Outcome {
        let record = |id: Id, message: String, lost: &str, fix: &str| {
            vec![Diagnostic::new(id, message).lost(lost).fix(Fix::command(
                fix,
                Applicability::None,
                argv.clone(),
            ))]
        };
        Outcome::refused(match self {
            Failure::Usage(id, message) => record(
                id,
                message,
                "Nothing ran.",
                "Correct the command and run it again",
            ),
            Failure::Environment(message) => record(
                ENVIRONMENT,
                message,
                "The operation could not run on this machine.",
                "Install what the message names and run the operation again",
            ),
            Failure::Check(message) => record(
                CHECK_FAILED,
                message,
                "This check does not qualify.",
                "Repair what the check names and rerun it",
            ),
            Failure::Findings(findings) | Failure::Admission(findings) => findings,
            failure @ (Failure::Internal(_) | Failure::Compile(_)) => record(
                ids::CLI_INTERNAL,
                failure.to_string(),
                "The operation stopped on a defect in the tool or its sources.",
                "Report the defect with this command and its envelope",
            ),
        })
    }
}

/// A finding for a check that ran and failed.
pub fn check_failed(message: impl Into<String>, rerun: &[&str]) -> Diagnostic {
    Diagnostic::new(CHECK_FAILED, message)
        .lost("This check does not qualify.")
        .fix(Fix::command(
            "Repair what the check names and rerun it",
            Applicability::None,
            rerun.iter().copied(),
        ))
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Usage(_, m)
            | Failure::Environment(m)
            | Failure::Check(m)
            | Failure::Internal(m) => f.write_str(m),
            Failure::Compile(error) => write!(f, "app compilation refused: {error:?}"),
            Failure::Findings(findings) | Failure::Admission(findings) => {
                let separator = if matches!(self, Failure::Admission(_)) {
                    "\n"
                } else {
                    "; "
                };
                for (index, diagnostic) in findings.iter().enumerate() {
                    if index != 0 {
                        f.write_str(separator)?;
                    }
                    if let Some(range) = &diagnostic.range {
                        write!(f, "{}:{}:{}: ", range.file, range.line, range.column)?;
                    }
                    f.write_str(&diagnostic.message)?;
                }
                Ok(())
            }
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure::Internal(message)
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Failure::Internal(message.into())
    }
}

impl From<Failure> for String {
    fn from(failure: Failure) -> Self {
        failure.to_string()
    }
}

#[cfg(test)]
#[path = "failure_tests.rs"]
mod tests;
