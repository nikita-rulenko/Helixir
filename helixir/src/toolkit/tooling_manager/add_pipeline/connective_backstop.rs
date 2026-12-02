//! Deterministic causal-connective backstop (#66 hardening).
//!
//! "Reasons in chains" is the product's flagship claim, yet a fresh user's
//! FIRST causal write depended entirely on the extractor's mood: it had to
//! split the clause into two atoms AND emit a relation, or no edge existed at
//! all (relation inference needs neighbours a fresh user does not have).
//! Measured live: three consecutive "X because Y" writes could produce zero
//! edges — worse on fallback-tier models.
//!
//! The backstop makes the floor deterministic: when the RAW message carries an
//! explicit causal connective, at least two atoms were stored from it, and the
//! whole pipeline produced ZERO relations — wire a BECAUSE edge between the
//! two atoms that best align with the clause's cause/effect sides. The LLM
//! path stays first and, when it works, produces richer edges; this fires only
//! when it produced nothing.

/// (connective, cause_side_is_second) — for "X because Y" the cause is the
/// SECOND clause; for "X therefore Y" the cause is the FIRST.
const CONNECTIVES: &[(&str, bool)] = &[
    (" because ", true),
    (" therefore ", false),
    (" потому что ", true),
    (" так как ", true),
    (" из-за ", true),
    (" поэтому ", false),
];

/// Split `message` at the first known causal connective. Returns
/// `(cause_text, effect_text)` or None when no connective is present.
pub(super) fn split_causal(message: &str) -> Option<(String, String)> {
    let lower = message.to_lowercase();
    for (conn, cause_is_second) in CONNECTIVES {
        if let Some(pos) = lower.find(conn) {
            let first = message[..pos].trim().to_string();
            let second = message[pos + conn.len()..].trim().to_string();
            if first.is_empty() || second.is_empty() {
                return None;
            }
            return Some(if *cause_is_second {
                (second, first)
            } else {
                (first, second)
            });
        }
    }
    None
}

/// Crude-but-deterministic token overlap: how many words (len > 3) of
/// `clause` appear in `atom`.
fn overlap(atom: &str, clause: &str) -> usize {
    let atom_lower = atom.to_lowercase();
    clause
        .to_lowercase()
        .split_whitespace()
        .filter(|w| w.len() > 3)
        .filter(|w| atom_lower.contains(*w))
        .count()
}

/// Pick (cause_atom_index, effect_atom_index) among the stored atoms by
/// aligning each clause side with its best-overlapping atom. Returns None
/// when both sides land on the SAME atom (no pair to wire).
pub(super) fn pick_cause_effect(
    atom_texts: &[&str],
    cause_text: &str,
    effect_text: &str,
) -> Option<(usize, usize)> {
    let best = |clause: &str| -> usize {
        atom_texts
            .iter()
            .enumerate()
            .max_by_key(|(_, a)| overlap(a, clause))
            .map(|(i, _)| i)
            .unwrap_or(0)
    };
    let cause = best(cause_text);
    let effect = best(effect_text);
    if cause == effect {
        None
    } else {
        Some((cause, effect))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_orients_causal_clauses() {
        let (cause, effect) = split_causal("The deploy failed because the token expired").unwrap();
        assert_eq!(cause, "the token expired");
        assert_eq!(effect, "The deploy failed");

        let (cause, effect) = split_causal("Кэш прогрет, поэтому ответы быстрые").unwrap();
        assert_eq!(cause, "Кэш прогрет,");
        assert_eq!(effect, "ответы быстрые");

        assert!(split_causal("no connective here").is_none());
    }

    #[test]
    fn aligns_atoms_to_clause_sides() {
        let atoms = [
            "The deploy failed on the third stage.",
            "The auth token expired at midnight.",
        ];
        let picked = pick_cause_effect(&atoms, "the token expired", "the deploy failed");
        assert_eq!(picked, Some((1, 0)), "cause=token atom, effect=deploy atom");

        // Both sides matching one atom → no pair.
        let one = ["everything in one atom about deploy and token"];
        assert!(pick_cause_effect(&one, "token", "deploy").is_none());
    }
}

// ── #66: structural connectives — the same deterministic floor for the
// associative arsenal. "X is part of Y" / "X is a kind of Y" states the
// edge in plain words; whether it exists must not depend on the model's
// mood. Unlike the causal backstop this does NOT wait for zero relations:
// an explicit structural statement can ground an edge when BOTH endpoints
// exist as independent facts. Two details about one subject are not a pair.
// add_relation's duplicate guard soft-skips when the LLM already built it.

use crate::toolkit::mind_toolbox::reasoning::ReasoningType;

/// (connective, edge type). Direction is always first-clause → second-clause:
/// "X is part of Y" wires X -PART_OF-> Y (component → whole), and
/// "X is a kind of Y" wires X -IS_A-> Y (narrow → broad).
const STRUCTURAL_CONNECTIVES: &[(&str, ReasoningType)] = &[
    (" is part of ", ReasoningType::PartOf),
    (" is a component of ", ReasoningType::PartOf),
    (" is a module of ", ReasoningType::PartOf),
    (" является частью ", ReasoningType::PartOf),
    (" входит в состав ", ReasoningType::PartOf),
    (" is a kind of ", ReasoningType::IsA),
    (" is a type of ", ReasoningType::IsA),
    (" is a variety of ", ReasoningType::IsA),
    (" это разновидность ", ReasoningType::IsA),
    (" это вид ", ReasoningType::IsA),
];

/// Split `message` at the first structural connective. Returns
/// `(edge_type, from_text, to_text)` — from is the part/narrow side.
pub(super) fn split_structural(message: &str) -> Option<(ReasoningType, String, String)> {
    // Work in original UTF-8 byte offsets: lowercasing an earlier character
    // (for example İ) can change its byte length.
    for (pos, _) in message.char_indices() {
        for (conn, edge) in STRUCTURAL_CONNECTIVES {
            if message
                .get(pos..pos + conn.len())
                .is_none_or(|candidate| candidate.to_lowercase() != *conn)
            {
                continue;
            }
            let first = statement_side(&message[..pos], true)
                .trim()
                .trim_end_matches([',', ';'])
                .to_string();
            let second = statement_side(&message[pos + conn.len()..], false)
                .trim()
                .to_string();
            if first.is_empty() || second.is_empty() {
                return None;
            }
            return Some((*edge, first, second));
        }
    }
    None
}

/// Bound the subject/object to its sentence; later details are not endpoints.
fn statement_side(text: &str, preceding: bool) -> &str {
    let mut side = text;
    for (pos, ch) in text.char_indices() {
        let next = pos + ch.len_utf8();
        let boundary = ch == '\n'
            || (matches!(ch, '.' | '!' | '?')
                && text[next..].chars().next().is_none_or(char::is_whitespace));
        if boundary {
            if preceding {
                side = &text[next..];
            } else {
                return &text[..pos];
            }
        }
    }
    side
}

fn structural_tokens(text: &str) -> std::collections::BTreeSet<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
        .filter(|token| !token.is_empty() && !matches!(*token, "the" | "a" | "an" | "и" | "это"))
        .map(str::to_owned)
        .collect()
}

/// Select distinct, unambiguous facts about the two explicit endpoints.
///
/// Each fact must contain every discriminating token of its endpoint and none
/// of the other endpoint's tokens. A whole classification sentence plus an
/// unrelated detail about the same subject cannot invent a category fact.
pub(super) fn pick_structural_pair(
    atom_texts: &[&str],
    from_text: &str,
    to_text: &str,
) -> Option<(usize, usize)> {
    let from = structural_tokens(from_text);
    let to = structural_tokens(to_text);
    let from_only = from
        .difference(&to)
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let to_only = to
        .difference(&from)
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    if from_only.is_empty() || to_only.is_empty() {
        return None;
    }
    let atoms = atom_texts
        .iter()
        .map(|text| structural_tokens(text))
        .collect::<Vec<_>>();
    let unique = |own: &std::collections::BTreeSet<String>, other| {
        let mut matches = atoms
            .iter()
            .enumerate()
            .filter(|(_, tokens)| own.is_subset(tokens) && tokens.is_disjoint(other))
            .map(|(index, _)| index);
        let selected = matches.next()?;
        matches.next().is_none().then_some(selected)
    };
    let from = unique(&from_only, &to_only)?;
    let to = unique(&to_only, &from_only)?;
    (from != to).then_some((from, to))
}

#[cfg(test)]
mod structural_tests {
    use super::*;

    #[test]
    fn splits_part_of_and_is_a_in_both_languages() {
        let (t, from, to) =
            split_structural("The billing worker is part of the payments platform").unwrap();
        assert_eq!(t, ReasoningType::PartOf);
        assert_eq!(from, "The billing worker");
        assert_eq!(to, "the payments platform");

        let (t, from, to) =
            split_structural("Сшивка это разновидность фоновой курации графа").unwrap();
        assert_eq!(t, ReasoningType::IsA);
        assert_eq!(from, "Сшивка");
        assert_eq!(to, "фоновой курации графа");

        assert!(split_structural("nothing structural here").is_none());
    }

    #[test]
    fn aligns_independent_structural_endpoints_in_their_direction() {
        let atoms = [
            "The payments platform hosts every money-touching service.",
            "The billing worker sends the invoices.",
        ];
        let picked = pick_structural_pair(&atoms, "the billing worker", "the payments platform");
        assert_eq!(
            picked,
            Some((1, 0)),
            "part=billing atom, whole=platform atom"
        );
    }

    #[test]
    fn later_sentences_do_not_supply_structural_endpoint_words() {
        let (_, from, to) = split_structural(
            "Earlier context. The graphlet store is a kind of embedded database. It keeps an index in a file.",
        ).unwrap();
        assert_eq!(from, "The graphlet store");
        assert_eq!(to, "embedded database");
        let (_, from, _) = split_structural("İndex store IS A KIND OF embedded database.").unwrap();
        assert_eq!(from, "İndex store");
        let (_, from, to) =
            split_structural("Schema v2.3 store is a kind of database v1.2.").unwrap();
        assert_eq!(
            (from.as_str(), to.as_str()),
            ("Schema v2.3 store", "database v1.2")
        );
    }

    #[test]
    fn classification_and_same_subject_detail_are_not_two_endpoints() {
        let atoms = [
            "The graphlet_18ed6f9770f97388 store is a kind of embedded database",
            "The graphlet_18ed6f9770f97388 store keeps its whole index in a single memory-mapped file",
        ];
        assert_eq!(
            pick_structural_pair(
                &atoms,
                "The graphlet_18ed6f9770f97388 store",
                "embedded database"
            ),
            None
        );
    }

    #[test]
    fn independent_category_fact_is_required_even_with_other_relations() {
        let atoms = [
            "The graphlet store is a kind of embedded database",
            "The graphlet store keeps its index in a file",
            "An embedded database runs inside the application process",
        ];
        assert_eq!(
            pick_structural_pair(&atoms, "The graphlet store", "embedded database"),
            Some((1, 2))
        );
    }

    #[test]
    fn unrelated_zero_overlap_partial_and_ambiguous_matches_are_rejected() {
        for atoms in [
            vec!["A worker sends invoices", "An unrelated platform exists"],
            vec!["The billing worker sends invoices", "A platform exists"],
            vec![
                "The billing worker sends invoices",
                "The payments platform exists",
                "The payments platform hosts services",
            ],
        ] {
            assert_eq!(
                pick_structural_pair(&atoms, "the billing worker", "the payments platform"),
                None
            );
        }
    }
}
