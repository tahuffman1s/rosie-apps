//! The drawn pictures, from `pictures.txt`: a name, then the rows, `#` for black. Drawn for this
//! app. The name is the key of the saved state, so a picture keeps its name once released.

use std::sync::OnceLock;

use crate::grid::Picture;

const TEXT: &str = include_str!("../pictures.txt");

/// Every picture with its name, in the order of the gallery.
pub fn all() -> &'static [(&'static str, Picture)] {
    static ALL: OnceLock<Vec<(&str, Picture)>> = OnceLock::new();
    ALL.get_or_init(|| {
        TEXT.split("\n\n")
            .filter_map(|block| {
                let mut lines = block.lines().filter(|l| !l.is_empty());
                Some((lines.next()?, Picture::parse(lines)?))
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solve::solvable;

    #[test]
    fn every_picture_can_be_solved_without_guessing() {
        let bad: Vec<&str> = all()
            .iter()
            .filter(|(_, p)| !solvable(p))
            .map(|(n, _)| *n)
            .collect();
        assert!(bad.is_empty(), "need a guess: {bad:?}");
    }

    #[test]
    fn every_block_is_a_picture_with_its_own_name() {
        assert_eq!(all().len(), TEXT.trim().split("\n\n").count());
        assert_eq!(all().len(), 30, "the gallery is one page of 5 by 6");
        let mut names: Vec<_> = all().iter().map(|(n, _)| n).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all().len());
    }
}
