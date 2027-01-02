//! `priory count run [DIR] RUNBOOK`: the holder of a standalone runbook runs its count once.

use priory_core::state;
use priory_factory::factory;
use priory_runtime::runtime;
use std::process::ExitCode;

/// Runs `priory count` with the arguments after the verb.
pub(crate) fn run(args: Vec<String>) -> ExitCode {
    let (dir, runbook) = match &args[..] {
        [verb, runbook] if verb == "run" => (None, runbook),
        [verb, dir, runbook] if verb == "run" => (Some(dir.as_str()), runbook),
        _ => return super::usage(),
    };
    if runbook.starts_with('-') {
        return super::usage();
    }
    let Some(factory) = super::load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let ran = state::read_only()
        .and_then(|db| priory_core::count::run::run(&factory, &db, &runtime::home(), runbook));
    match ran {
        Ok(ran) => {
            println!("{}", ran.said);
            match ran.failed {
                None => ExitCode::SUCCESS,
                Some(detail) => {
                    eprintln!("priory count run: {detail}");
                    ExitCode::FAILURE
                }
            }
        }
        Err(error) => super::exit("count run", Err(error)),
    }
}
