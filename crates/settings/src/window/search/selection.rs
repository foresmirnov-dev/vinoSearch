//! Which results are selected, and how clicks and keys change that: as in a
//! file manager.

use std::collections::BTreeSet;

#[derive(Debug, Default)]
pub struct Selection {
    paths: BTreeSet<String>,
    /// Where a range starts.
    anchor: Option<String>,
    /// The last result clicked or moved to, selected or not.
    lead: Option<String>,
}

impl Selection {
    pub fn has(&self, path: &str) -> bool {
        self.paths.contains(path)
    }

    pub fn several(&self) -> bool {
        self.paths.len() > 1
    }

    pub fn lead(&self) -> Option<&str> {
        self.lead.as_deref()
    }

    pub fn clear(&mut self) {
        *self = Selection::default();
    }

    pub fn only(&mut self, path: &str) {
        self.paths = BTreeSet::from([path.to_owned()]);
        self.start_at(path);
    }

    pub fn toggle(&mut self, path: &str) {
        if !self.paths.remove(path) {
            self.paths.insert(path.to_owned());
        }
        self.start_at(path);
    }

    /// Selects from the anchor to `path`, in `order`, in place of what was selected.
    pub fn extend_to(&mut self, path: &str, order: &[String]) {
        let place = |of: &str| order.iter().position(|p| p == of);
        let anchor = self.anchor.as_deref().and_then(place);
        let (Some(from), Some(to)) = (anchor, place(path)) else {
            return self.only(path);
        };
        self.paths = order[from.min(to)..=from.max(to)].iter().cloned().collect();
        self.lead = Some(path.to_owned());
    }

    pub fn all(&mut self, order: &[String]) {
        self.paths = order.iter().cloned().collect();
    }

    /// Drops what is no longer shown.
    pub fn keep_shown(&mut self, order: &[String]) {
        let gone = |path: &String| !order.contains(path);
        self.paths.retain(|p| !gone(p));
        self.anchor.take_if(|p| gone(p));
        self.lead.take_if(|p| gone(p));
    }

    fn start_at(&mut self, path: &str) {
        self.anchor = Some(path.to_owned());
        self.lead = Some(path.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order() -> Vec<String> {
        ["a", "b", "c", "d"].map(str::to_owned).to_vec()
    }

    fn selected(s: &Selection) -> Vec<&str> {
        s.paths.iter().map(String::as_str).collect()
    }

    #[test]
    fn a_range_grows_and_shrinks_from_where_it_started_either_way() {
        let mut s = Selection::default();
        s.only("b");
        s.extend_to("d", &order());
        assert_eq!(selected(&s), ["b", "c", "d"]);
        s.extend_to("c", &order());
        assert_eq!(selected(&s), ["b", "c"]);
        s.extend_to("a", &order());
        assert_eq!(selected(&s), ["a", "b"]);
    }

    #[test]
    fn a_range_starts_at_the_last_one_toggled() {
        let mut s = Selection::default();
        s.only("a");
        s.toggle("c");
        assert_eq!(selected(&s), ["a", "c"]);
        s.extend_to("d", &order());
        assert_eq!(selected(&s), ["c", "d"]);
    }

    #[test]
    fn a_range_from_nowhere_is_the_one_result() {
        let mut s = Selection::default();
        s.extend_to("c", &order());
        assert_eq!(selected(&s), ["c"]);
    }

    #[test]
    fn a_result_no_longer_shown_is_not_selected_and_starts_no_range() {
        let mut s = Selection::default();
        s.all(&order());
        s.toggle("a");
        s.keep_shown(&order()[1..3]);
        assert_eq!(selected(&s), ["b", "c"]);
        s.extend_to("c", &order()[1..3]);
        assert_eq!(selected(&s), ["c"]);
    }
}
