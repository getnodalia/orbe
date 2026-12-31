// SPDX-License-Identifier: MIT
//! What a debugger is told: where a script was, line by line, and what it knew there.

use crate::interp::{Limits, NoHost, Vm};
use crate::parser::Script;
use crate::ScriptError;
use orbe_core::Variant;

/// The lines a script ran from the first one that asks to stop, or the one that failed, until the
/// call ended. The script is not held there: it goes on, and this is what it saw.
#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    /// Each line as it was about to run; the first is the one reached.
    pub steps: Vec<Step>,
    /// What went wrong at the last step, when something did.
    pub error: Option<String>,
}

impl Stop {
    /// The line that was reached, counted from 1.
    pub fn line(&self) -> u32 {
        self.steps.first().map_or(0, Step::line)
    }

    /// The next step after `from` that is not inside a function called there.
    pub fn over(&self, from: usize) -> Option<usize> {
        self.next_at(from, self.steps.get(from)?.depth)
    }

    /// The next step after `from` in the function that called this one.
    pub fn out(&self, from: usize) -> Option<usize> {
        self.next_at(from, self.steps.get(from)?.depth.checked_sub(1)?)
    }

    fn next_at(&self, from: usize, depth: usize) -> Option<usize> {
        let mut rest = self.steps.iter().enumerate().skip(from + 1);
        rest.find(|(_, s)| s.depth <= depth).map(|(i, _)| i)
    }
}

/// What was known as one line was about to run.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// The functions under way, the innermost first, and at the end the script itself with its
    /// own variables. Only the innermost ones are kept when there are very many.
    pub calls: Vec<Call>,
    /// How many functions were under way.
    pub depth: usize,
    /// What the script asks its host about by name, such as the properties of its node.
    pub properties: Vec<(String, Variant)>,
}

impl Step {
    /// The line about to run, counted from 1.
    pub fn line(&self) -> u32 {
        self.calls.first().map_or(0, |c| c.line)
    }

    /// The value of an expression in the call `call` places out from the innermost, with what was
    /// known then. It can use the language's own functions, not those of the script or the host.
    pub fn evaluate(&self, call: usize, expression: &str) -> Result<Variant, ScriptError> {
        let own = self.calls.get(call).into_iter();
        let mut known = self.properties.clone();
        // The later ones hide the earlier ones.
        for c in self.calls.last().into_iter().chain(own) {
            known.extend(c.variables.iter().cloned());
        }
        let limits = Limits {
            steps: 10_000,
            ..Limits::default()
        };
        let mut vm = Vm::with_limits(Script::default(), limits);
        for (name, value) in known {
            vm.set_global(&name, value);
        }
        vm.evaluate(&Script::expression(expression)?, &mut NoHost)
    }
}

/// A function under way.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// Its name, after its class's when it is a method; empty for the script outside any function.
    pub name: String,
    /// The line it is at, counted from 1.
    pub line: u32,
    /// Whether it is written in this script, and not in another one that lends its classes.
    pub own: bool,
    /// Its variables, the innermost block's first.
    pub variables: Vec<(String, Variant)>,
}
