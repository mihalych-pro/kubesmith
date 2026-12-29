//! Undo and redo over the operations of a kubeconfig model.

use std::collections::VecDeque;
use std::fmt;

use super::{Kubeconfig, Operation, Refusal};
use crate::yaml::YamlError;

/// The change of one history step: the texts before and after it
/// between their common start and their common end.
#[derive(Clone)]
struct Step {
    /// The byte position where the texts start to differ.
    start: usize,
    /// The differing part of the text before the operation.
    before: String,
    /// The differing part of the text after the operation.
    after: String,
}

impl Step {
    /// Return the step from the text `before` to the text `after`.
    fn between(before: &str, after: &str) -> Self {
        let longest = before.len().min(after.len());
        let mut start = before
            .bytes()
            .zip(after.bytes())
            .take_while(|(old, new)| old == new)
            .count();
        while !before.is_char_boundary(start) {
            start -= 1;
        }
        let mut end = before
            .bytes()
            .rev()
            .zip(after.bytes().rev())
            .take(longest - start)
            .take_while(|(old, new)| old == new)
            .count();
        while !before.is_char_boundary(before.len() - end)
            || !after.is_char_boundary(after.len() - end)
        {
            end -= 1;
        }
        Self {
            start,
            before: before[start..before.len() - end].to_owned(),
            after: after[start..after.len() - end].to_owned(),
        }
    }

    /// Return `text`, the text after the step, as it was before the step.
    fn undo(&self, text: &str) -> String {
        replace_part(text, self.start, self.after.len(), &self.before)
    }

    /// Return `text`, the text before the step, as it is after the step.
    fn redo(&self, text: &str) -> String {
        replace_part(text, self.start, self.before.len(), &self.after)
    }

    /// Return the number of bytes that the step keeps.
    fn size(&self) -> usize {
        self.before.len() + self.after.len()
    }
}

/// Return `text` with the `length` bytes at `start` replaced by `part`.
fn replace_part(text: &str, start: usize, length: usize, part: &str) -> String {
    let mut result = String::with_capacity(text.len() - length + part.len());
    result.push_str(&text[..start]);
    result.push_str(part);
    result.push_str(&text[start + length..]);
    result
}

/// A kubeconfig model with undo, redo and a mark of the last save.
///
/// Each step keeps only the changed part of the text.
/// Undo and redo apply that part to the current text and read the result
/// again, which takes about as long as opening the file.
///
/// `Debug` shows the current model, which masks secrets, and only the
/// numbers of steps and bytes. It shows no saved text.
#[derive(Clone)]
pub struct History {
    current: Kubeconfig,
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    saved_text: String,
    limit: usize,
}

impl History {
    /// Start a history for `model`. The text of `model` is the save mark.
    /// The history keeps at most `limit` steps and drops the oldest step
    /// first.
    pub fn new(model: Kubeconfig, limit: usize) -> Self {
        let saved_text = model.document().render();
        Self {
            current: model,
            undo: VecDeque::new(),
            redo: Vec::new(),
            saved_text,
            limit,
        }
    }

    /// Return the current model.
    pub fn model(&self) -> &Kubeconfig {
        &self.current
    }

    /// Replace the current document text as one undoable history step.
    /// The caller must validate the parsed model before calling this method.
    pub fn replace_text(&mut self, text: &str) -> Result<bool, YamlError> {
        let before = self.current.document().render();
        if before == text {
            return Ok(false);
        }
        let next = Kubeconfig::parse(text)?;
        self.current = next;
        self.record_change(&before, text);
        Ok(true)
    }

    /// Apply `operation` to the current model. An operation that changes
    /// the text adds a step and clears the steps that redo can apply.
    ///
    /// # Errors
    ///
    /// Returns the [`Refusal`] of the model. The model and the history are
    /// then unchanged.
    pub fn apply(&mut self, operation: &Operation) -> Result<(), Refusal> {
        let before = self.current.document().render();
        let after = self.current.apply_and_render(operation)?;
        self.record_change(&before, &after);
        Ok(())
    }

    /// Apply `operations` in order as one undo step. An empty group or a
    /// group with the same final text leaves the model and history unchanged.
    /// A changed group clears the redo steps.
    ///
    /// # Errors
    ///
    /// Returns the first [`Refusal`] of the model. The model, save mark,
    /// undo steps and redo steps are then unchanged.
    pub fn apply_group(&mut self, operations: &[Operation]) -> Result<(), Refusal> {
        if operations.is_empty() {
            return Ok(());
        }
        let before = self.current.document().render();
        let mut next = self.current.clone();
        for operation in operations {
            next.apply(operation)?;
        }
        let after = next.document().render();
        if after == before {
            return Ok(());
        }
        self.current = next;
        self.record_change(&before, &after);
        Ok(())
    }

    /// Keep one step for changed text and remove the redo steps.
    fn record_change(&mut self, before: &str, after: &str) {
        if after == before {
            return;
        }
        self.redo.clear();
        if self.limit == 0 {
            return;
        }
        if self.undo.len() == self.limit {
            self.undo.pop_front();
        }
        self.undo.push_back(Step::between(before, after));
    }

    /// Return the byte count after the next undo or redo, without taking the step.
    pub fn next_len(&self, redo: bool) -> Option<usize> {
        let (remove, insert) = if redo {
            let step = self.redo.last()?;
            (&step.before, &step.after)
        } else {
            let step = self.undo.back()?;
            (&step.after, &step.before)
        };
        Some(self.current.document().render().len() - remove.len() + insert.len())
    }

    /// Undo the last step. Return false when there is no step to undo.
    ///
    /// # Errors
    ///
    /// Returns the error of the read of the text before the step. That text
    /// was read before, so this does not occur in practice. The history is
    /// then unchanged.
    pub fn undo(&mut self) -> Result<bool, YamlError> {
        let Some(step) = self.undo.pop_back() else {
            return Ok(false);
        };
        let text = step.undo(&self.current.document().render());
        match Kubeconfig::parse(&text) {
            Ok(model) => {
                self.current = model;
                self.redo.push(step);
                Ok(true)
            }
            Err(error) => {
                self.undo.push_back(step);
                Err(error)
            }
        }
    }

    /// Apply again the last undone step. Return false when there is none.
    ///
    /// # Errors
    ///
    /// Returns the error of the read of the text after the step. That text
    /// was read before, so this does not occur in practice. The history is
    /// then unchanged.
    pub fn redo(&mut self) -> Result<bool, YamlError> {
        let Some(step) = self.redo.pop() else {
            return Ok(false);
        };
        let text = step.redo(&self.current.document().render());
        match Kubeconfig::parse(&text) {
            Ok(model) => {
                self.current = model;
                self.undo.push_back(step);
                Ok(true)
            }
            Err(error) => {
                self.redo.push(step);
                Err(error)
            }
        }
    }

    /// Return true when there is a step to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Return true when there is a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Set the save mark to the current text.
    pub fn mark_saved(&mut self) {
        self.saved_text = self.current.document().render();
    }

    /// Return true when the current text differs from the text of the
    /// last save mark.
    pub fn is_changed(&self) -> bool {
        self.current.document().render() != self.saved_text
    }

    /// Return the number of bytes that the undo and redo steps keep.
    fn step_bytes(&self) -> usize {
        self.undo.iter().chain(&self.redo).map(Step::size).sum()
    }
}

impl fmt::Debug for History {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("History")
            .field("current", &self.current)
            .field("undo_steps", &self.undo.len())
            .field("redo_steps", &self.redo.len())
            .field("step_bytes", &self.step_bytes())
            .field("limit", &self.limit)
            .field("changed", &self.is_changed())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{EntryKind, EntryRef};

    const TEXT: &str = "\
clusters:
- name: dev # main
  cluster:
    server: https://dev.example.invalid
contexts:
- name: c
  context:
    cluster: dev
current-context: c
";

    fn history(limit: usize) -> History {
        History::new(Kubeconfig::parse(TEXT).expect("text parses"), limit)
    }

    fn rename(to: &str) -> Operation {
        Operation::RenameEntry {
            entry: EntryRef {
                kind: EntryKind::Cluster,
                index: 0,
            },
            to: to.to_owned(),
        }
    }

    fn text(history: &History) -> String {
        history.model().document().render()
    }

    #[test]
    fn undo_of_a_rename_restores_the_text_and_redo_applies_it_again() {
        let mut history = history(10);
        history.apply(&rename("dev-eu")).expect("rename applies");
        let renamed = text(&history);
        assert_ne!(renamed, TEXT);

        assert!(history.undo().expect("undo reads"));
        assert_eq!(text(&history), TEXT);
        assert!(history.redo().expect("redo reads"));
        assert_eq!(text(&history), renamed);
    }

    #[test]
    fn optimized_edit_preserves_comments_unknown_fields_and_unicode() {
        let original = r#"# header
clusters:
- name: dev # keep
  cluster:
    server: https://dev.example.invalid
  x-owner: "команда 🚀"
"#;
        let mut history = History::new(Kubeconfig::parse(original).expect("text parses"), 2);
        let operation = Operation::SetField {
            entry: EntryRef {
                kind: EntryKind::Cluster,
                index: 0,
            },
            field: crate::yaml::YamlPath::root().key("server"),
            value: crate::yaml::Scalar::String("https://prod.example.invalid".to_owned()),
        };

        history.apply(&operation).expect("edit applies");
        let edited = text(&history);
        assert!(edited.starts_with("# header\n"));
        assert!(edited.contains("# keep"));
        assert!(edited.contains("x-owner: \"команда 🚀\""));
        assert!(history.undo().expect("undo reads"));
        assert_eq!(text(&history), original);
        assert!(history.redo().expect("redo reads"));
        assert_eq!(text(&history), edited);
    }

    #[test]
    fn undo_and_redo_without_steps_change_nothing() {
        let mut history = history(10);
        assert!(!history.can_undo() && !history.can_redo());
        assert!(!history.undo().expect("undo reads"));
        assert!(!history.redo().expect("redo reads"));
        assert_eq!(text(&history), TEXT);
    }

    #[test]
    fn refused_and_unchanged_operations_add_no_step() {
        let mut history = history(10);
        assert!(history.apply(&rename("")).is_err());
        history.apply(&rename("dev")).expect("same name applies");
        assert!(!history.can_undo());
    }

    #[test]
    fn a_new_operation_clears_redo() {
        let mut history = history(10);
        history.apply(&rename("a")).expect("rename applies");
        assert!(history.undo().expect("undo reads"));
        assert!(history.can_redo());
        history.apply(&rename("b")).expect("rename applies");
        assert!(!history.can_redo());
    }

    #[test]
    fn the_limit_drops_the_oldest_step() {
        let mut history = history(2);
        for name in ["a", "b", "c"] {
            history.apply(&rename(name)).expect("rename applies");
        }
        assert!(history.undo().expect("undo reads"));
        assert!(history.undo().expect("undo reads"));
        assert!(!history.undo().expect("undo reads"));
        assert!(text(&history).contains("- name: a # main"));
    }

    #[test]
    fn a_limit_of_zero_keeps_no_step() {
        let mut history = history(0);
        history.apply(&rename("a")).expect("rename applies");
        assert!(!history.can_undo());
        assert!(text(&history).contains("- name: a # main"));
    }

    #[test]
    fn is_changed_compares_with_the_last_save_mark() {
        let mut history = history(10);
        assert!(!history.is_changed());
        history.apply(&rename("a")).expect("rename applies");
        assert!(history.is_changed());
        history.mark_saved();
        assert!(!history.is_changed());
        assert!(history.undo().expect("undo reads"));
        assert!(history.is_changed());
        assert!(history.redo().expect("redo reads"));
        assert!(!history.is_changed());
    }

    #[test]
    fn a_group_creates_a_complete_cluster_as_one_undo_step() {
        let original = format!("# header\n{TEXT}x-extra: value # keep\n");
        let mut history = History::new(Kubeconfig::parse(&original).expect("text parses"), 1);
        history
            .apply_group(&[
                Operation::AddEntry {
                    kind: EntryKind::Cluster,
                    name: "dev-ä".to_owned(),
                },
                Operation::SetField {
                    entry: EntryRef {
                        kind: EntryKind::Cluster,
                        index: 1,
                    },
                    field: crate::yaml::YamlPath::root().key("server"),
                    value: crate::yaml::Scalar::String("https://new.example.invalid".to_owned()),
                },
            ])
            .expect("group applies");

        let clusters = history.model().view().clusters.as_ref().expect("clusters");
        assert_eq!(clusters.len(), 2);
        assert_eq!(clusters[1].name.as_deref(), Some("dev-ä"));
        assert_eq!(
            clusters[1]
                .cluster
                .as_ref()
                .expect("cluster")
                .server
                .as_deref(),
            Some("https://new.example.invalid")
        );
        let after = text(&history);
        assert!(after.starts_with("# header\n"));
        assert!(after.contains("- name: dev # main\n"));
        assert!(after.ends_with("x-extra: value # keep\n"));
        assert!(history.is_changed());
        history.mark_saved();
        assert!(!history.is_changed());

        assert!(history.undo().expect("undo reads"));
        assert_eq!(text(&history), original);
        assert!(history.is_changed());
        assert!(!history.can_undo());
        assert!(history.redo().expect("redo reads"));
        assert_eq!(text(&history), after);
        assert!(!history.is_changed());
        assert!(!history.can_redo());
    }

    #[test]
    fn a_refused_group_preserves_model_save_mark_undo_redo_and_budget() {
        let mut history = history(2);
        history.apply(&rename("a")).expect("rename applies");
        history.apply(&rename("b")).expect("rename applies");
        history.mark_saved();
        let saved = text(&history);
        assert!(history.undo().expect("undo reads"));
        let before = text(&history);
        let model = history.model().clone();
        let bytes = history.step_bytes();
        let missing = EntryRef {
            kind: EntryKind::Cluster,
            index: 10,
        };

        assert_eq!(
            history.apply_group(&[
                rename("candidate"),
                Operation::RenameEntry {
                    entry: missing,
                    to: "missing".to_owned(),
                },
            ]),
            Err(Refusal::MissingEntry(missing))
        );
        assert_eq!(text(&history), before);
        assert_eq!(history.model().view(), model.view());
        assert_eq!(history.model().extras(), model.extras());
        assert_eq!(history.model().problems(), model.problems());
        assert_eq!(history.step_bytes(), bytes);
        assert!(history.is_changed());
        assert!(history.can_undo() && history.can_redo());

        assert!(history.redo().expect("redo reads"));
        assert_eq!(text(&history), saved);
        assert!(!history.is_changed());
        assert!(history.undo().expect("undo reads"));
        assert_eq!(text(&history), before);
        assert!(history.undo().expect("undo reads"));
        assert_eq!(text(&history), TEXT);
        assert!(!history.can_undo());
    }

    #[test]
    fn empty_and_text_identical_groups_preserve_redo_and_the_save_mark() {
        let mut history = history(2);
        history.apply(&rename("a")).expect("rename applies");
        history.mark_saved();
        let saved = text(&history);
        history.apply(&rename("b")).expect("rename applies");
        let next = text(&history);
        assert!(history.undo().expect("undo reads"));
        let bytes = history.step_bytes();

        for operations in [
            vec![],
            vec![rename("a")],
            vec![rename("temporary"), rename("a")],
        ] {
            history.apply_group(&operations).expect("group applies");
            assert_eq!(text(&history), saved);
            assert_eq!(history.step_bytes(), bytes);
            assert!(!history.is_changed());
            assert!(history.can_undo() && history.can_redo());
        }

        assert!(history.redo().expect("redo reads"));
        assert_eq!(text(&history), next);
        assert!(history.is_changed());
        assert!(history.undo().expect("undo reads"));
        assert_eq!(text(&history), saved);
        assert!(!history.is_changed());
        assert!(history.undo().expect("undo reads"));
        assert_eq!(text(&history), TEXT);
        assert!(!history.can_undo());
    }

    #[test]
    fn a_changed_group_clears_redo() {
        let mut history = history(2);
        history.apply(&rename("a")).expect("rename applies");
        assert!(history.undo().expect("undo reads"));
        assert!(history.can_redo());

        history
            .apply_group(&[rename("b"), rename("c")])
            .expect("group applies");
        assert_eq!(
            history.model().view().clusters.as_ref().unwrap()[0]
                .name
                .as_deref(),
            Some("c")
        );
        assert!(!history.can_redo());
        assert!(history.undo().expect("undo reads"));
        assert_eq!(text(&history), TEXT);
        assert!(!history.can_undo());
    }

    #[test]
    fn groups_share_the_step_limit_with_single_operations() {
        let mut history = history(2);
        history.apply(&rename("a")).expect("rename applies");
        let oldest = text(&history);
        history
            .apply_group(&[rename("b"), rename("c")])
            .expect("group applies");
        let grouped = text(&history);
        history.apply(&rename("d")).expect("rename applies");
        let newest = text(&history);

        assert!(history.undo().expect("undo reads"));
        assert_eq!(text(&history), grouped);
        assert!(history.undo().expect("undo reads"));
        assert_eq!(text(&history), oldest);
        assert!(!history.can_undo());
        assert!(history.redo().expect("redo reads"));
        assert_eq!(text(&history), grouped);
        assert!(history.redo().expect("redo reads"));
        assert_eq!(text(&history), newest);
    }

    #[test]
    fn a_group_with_zero_limit_changes_the_model_without_undo_steps() {
        let mut history = history(0);
        history
            .apply_group(&[rename("a"), rename("b")])
            .expect("group applies");
        assert_eq!(
            history.model().view().clusters.as_ref().unwrap()[0]
                .name
                .as_deref(),
            Some("b")
        );
        assert!(history.is_changed());
        assert!(!history.can_undo() && !history.can_redo());
        assert!(!history.undo().expect("undo reads"));
    }

    #[test]
    fn a_step_keeps_only_the_changed_part_of_a_large_file() {
        let mut text = String::from("clusters:\n");
        for index in 0..2000 {
            text.push_str(&format!(
                "- name: c{index}\n  cluster:\n    server: https://c{index}.example.invalid\n"
            ));
        }
        let mut history = History::new(Kubeconfig::parse(&text).expect("text parses"), 10);
        history
            .apply(&Operation::SetField {
                entry: EntryRef {
                    kind: EntryKind::Cluster,
                    index: 1000,
                },
                field: crate::yaml::YamlPath::root().key("server"),
                value: crate::yaml::Scalar::String("https://new.example.invalid".to_owned()),
            })
            .expect("set applies");
        assert!(text.len() > 100_000);
        assert!(history.step_bytes() < 100, "{}", history.step_bytes());
        assert!(history.undo().expect("undo reads"));
        assert_eq!(history.model().document().render(), text);
        assert!(history.step_bytes() < 100, "{}", history.step_bytes());
    }

    #[test]
    fn a_step_splits_texts_at_character_boundaries() {
        let step = Step::between("aäb", "aöb");
        assert_eq!(
            (step.start, step.before.as_str(), step.after.as_str()),
            (1, "ä", "ö")
        );
        let step = Step::between("abc", "abcabc");
        assert_eq!(
            (step.start, step.before.as_str(), step.after.as_str()),
            (3, "", "abc")
        );
    }

    proptest::proptest! {
        #[test]
        fn undo_and_redo_of_a_step_give_back_both_texts(
            before in "[aäb€\n]{0,12}",
            after in "[aäb€\n]{0,12}",
        ) {
            let step = Step::between(&before, &after);
            proptest::prop_assert_eq!(step.undo(&after), before.clone());
            proptest::prop_assert_eq!(step.redo(&before), after);
        }
    }
}
