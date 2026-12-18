//! Editing text in a field Phoxis draws: the caret, a selection, and the usual keys. Kept apart from drawing and
//! Windows so it can be tested.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextEdit {
    pub text: Vec<char>,
    /// where the caret is (a char index)
    pub caret: usize,
    /// the other end of the selection, if any
    pub anchor: Option<usize>,
}

impl TextEdit {
    pub fn new(text: &str) -> TextEdit {
        let text: Vec<char> = text.chars().collect();
        TextEdit { caret: text.len(), text, anchor: None }
    }

    pub fn string(&self) -> String {
        self.text.iter().collect()
    }

    /// The selected range (start, end), if anything is selected.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        (a != self.caret).then(|| (a.min(self.caret), a.max(self.caret)))
    }

    pub fn selected(&self) -> String {
        self.selection().map_or(String::new(), |(a, b)| self.text[a..b].iter().collect())
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.text.len();
    }

    /// Removes the selection; true if there was one.
    fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else { return false };
        self.text.drain(a..b);
        self.caret = a;
        self.anchor = None;
        true
    }

    /// Types `s` in place of the selection (or at the caret).
    pub fn insert(&mut self, s: &str) {
        self.delete_selection();
        for ch in s.chars().filter(|c| !c.is_control()) {
            self.text.insert(self.caret, ch);
            self.caret += 1;
        }
    }

    pub fn backspace(&mut self) {
        if !self.delete_selection() && self.caret > 0 {
            self.caret -= 1;
            self.text.remove(self.caret);
        }
    }

    pub fn delete(&mut self) {
        if !self.delete_selection() && self.caret < self.text.len() {
            self.text.remove(self.caret);
        }
    }

    /// Moves the caret to `to`; with `extend` (Shift) the selection grows, else it goes.
    pub fn move_to(&mut self, to: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = to.min(self.text.len());
    }

    pub fn left(&mut self, extend: bool) {
        // without Shift, a selection collapses to its start
        let to = match (extend, self.selection()) {
            (false, Some((a, _))) => a,
            _ => self.caret.saturating_sub(1),
        };
        self.move_to(to, extend);
    }

    pub fn right(&mut self, extend: bool) {
        let to = match (extend, self.selection()) {
            (false, Some((_, b))) => b,
            _ => self.caret + 1,
        };
        self.move_to(to, extend);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits() {
        let mut e = TextEdit::new("hello");
        e.left(false);
        e.left(true);
        e.left(true);
        assert_eq!(e.selected(), "ll");
        e.insert("LL");
        assert_eq!(e.string(), "heLLo");
        e.select_all();
        e.backspace();
        assert_eq!(e.string(), "");
        e.insert("ab\ncd");
        assert_eq!(e.string(), "abcd");
        e.move_to(0, false);
        e.delete();
        assert_eq!((e.string(), e.caret), ("bcd".to_string(), 0));
        e.right(true);
        e.right(false);
        assert_eq!((e.caret, e.selection()), (1, None));
    }
}
