//! Builds every chain of up to three layers and looks for each of its values in the report.

use std::fmt;
use std::io;
use std::sync::Arc;

use actionable_error::{Error, ErrorKind};

type Cause = Box<dyn std::error::Error + Send + Sync>;

/// Made on one line with one message, so that only their causes tell them apart.
fn ours(kind: ErrorKind, cause: Option<Cause>) -> Error {
    let error = Error::new(kind, "payments are down");
    match cause {
        Some(cause) => error.with_source(cause),
        None => error,
    }
}

#[derive(Debug)]
struct External {
    text: String,
    holds: Vec<Cause>,
    gives: Gives,
}

#[derive(Debug)]
enum Gives {
    Held(usize),
    TheSourceOfWhatItHolds,
}

impl fmt::Display for External {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for External {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self.gives {
            Gives::Held(index) => self.holds.get(index).map(|held| held.as_ref() as _),
            Gives::TheSourceOfWhatItHolds => self.holds.first()?.source(),
        }
    }
}

fn external(text: impl Into<String>, cause: Option<Cause>) -> External {
    External {
        text: text.into(),
        holds: cause.into_iter().collect(),
        gives: Gives::Held(0),
    }
}

fn skipping(text: String, held: Cause) -> External {
    External {
        text,
        holds: vec![held],
        gives: Gives::TheSourceOfWhatItHolds,
    }
}

fn two_attempts(first: Error, last: Error, given: usize) -> External {
    External {
        text: "gave up".into(),
        holds: vec![first.into(), last.into()],
        gives: Gives::Held(given),
    }
}

#[derive(Default)]
struct Values(Vec<String>);

impl Values {
    fn next(&mut self) -> String {
        let value = format!("<value {}>", self.0.len());
        self.0.push(value.clone());
        value
    }

    fn in_a_second_line(&mut self) -> String {
        format!("connect failed\n{}", self.next())
    }

    fn in_a_deeper_cause(&mut self) -> External {
        external("connect failed", Some(external(self.next(), None).into()))
    }
}

type Layer = fn(Option<Cause>, &mut Values) -> Result<Error, External>;

const DOWN: ErrorKind = ErrorKind::Unavailable;

fn held(below: Option<Cause>) -> Cause {
    below.unwrap_or_else(|| ours(DOWN, None).into())
}

const LAYERS: [(&str, Layer); 12] = [
    ("ours, internal", |below, _| {
        Ok(ours(ErrorKind::Internal, below))
    }),
    ("ours", |below, _| Ok(ours(DOWN, below))),
    ("ours with a context", |below, values| {
        Ok(ours(DOWN, below).with_context("order", values.next()))
    }),
    ("transparent", |below, _| {
        let held = held(below);
        Err(skipping(held.to_string(), held))
    }),
    ("adds a text and skips what it holds", |below, _| {
        let held = held(below);
        Err(skipping(format!("basket: {held}"), held))
    }),
    ("gives what it holds", |below, _| {
        Err(external("checkout failed", Some(held(below))))
    }),
    (
        "gives the first, the last has a second line",
        |below, values| {
            let last = external(values.in_a_second_line(), None);
            Err(two_attempts(
                ours(DOWN, below),
                ours(DOWN, Some(last.into())),
                0,
            ))
        },
    ),
    (
        "gives the last, the first has a second line",
        |below, values| {
            let first = external(values.in_a_second_line(), None);
            Err(two_attempts(
                ours(DOWN, Some(first.into())),
                ours(DOWN, below),
                1,
            ))
        },
    ),
    (
        "gives the first, the last has a deeper cause",
        |below, values| {
            let last = values.in_a_deeper_cause();
            Err(two_attempts(
                ours(DOWN, below),
                ours(DOWN, Some(last.into())),
                0,
            ))
        },
    ),
    (
        "gives the last, the first has a deeper cause",
        |below, values| {
            let first = values.in_a_deeper_cause();
            Err(two_attempts(
                ours(DOWN, Some(first.into())),
                ours(DOWN, below),
                1,
            ))
        },
    ),
    ("external", |below, _| {
        Err(external("connect failed", below))
    }),
    ("external with a second line", |below, values| {
        Err(external(values.in_a_second_line(), below))
    }),
];

#[derive(Clone, Copy, Debug)]
enum Container {
    None,
    Arc,
    Box,
    IoError,
}

impl Container {
    fn around(self, error: impl std::error::Error + Send + Sync + 'static) -> Cause {
        match self {
            Container::None => Box::new(error),
            Container::Arc => Box::new(Arc::new(error)),
            Container::Box => Box::new(Box::new(error)),
            Container::IoError => Box::new(io::Error::other(error)),
        }
    }
}

fn every_chain_of(levels: u32) -> impl Iterator<Item = Vec<(&'static str, Layer)>> {
    let layers = LAYERS.len();
    (0..layers.pow(levels)).map(move |chain| {
        (0..levels)
            .map(|level| LAYERS[chain / layers.pow(level) % layers])
            .collect()
    })
}

#[test]
fn every_value_of_every_chain_is_in_the_report_or_the_report_says_it_is_truncated() {
    let mut tested = 0;
    let mut hidden = Vec::new();

    for container in [
        Container::None,
        Container::Arc,
        Container::Box,
        Container::IoError,
    ] {
        for chain in (1..=3).flat_map(every_chain_of) {
            let mut values = Values::default();
            let mut top = Error::internal("top");
            let cause = chain.iter().rev().fold(None, |below, (_, layer)| {
                Some(match layer(below, &mut values) {
                    Ok(ours) => container.around(ours),
                    Err(external) => container.around(external),
                })
            });
            if let Some(cause) = cause {
                top = top.with_source(cause);
            }
            let report = format!("{top:?}");

            tested += 1;
            let all_shown = values.0.iter().all(|value| report.contains(value));
            if !all_shown && !report.contains("└─ ...") {
                let names: Vec<_> = chain.iter().map(|(name, _)| name).collect();
                hidden.push(format!("{names:?} in {container:?}\n{report}"));
            }
        }
    }

    assert_eq!(tested, 4 * (12 + 12 * 12 + 12 * 12 * 12));
    assert!(
        hidden.is_empty(),
        "{} of {tested} chains hide a value, the first: {}",
        hidden.len(),
        hidden[0]
    );
}
