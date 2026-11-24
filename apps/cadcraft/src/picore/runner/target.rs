//! The tab a request runs on. Protocol 5 names the drawing by its key, so a chat's work lands in its
//! own drawing whichever tab the user looks at; `drawing` then only says which copy to prefer.

use crate::picore::protocol::ErrorCode;

/// An open tab: its `DocState::uid` and its drawing's key.
pub(super) struct OpenTab<'a> {
    pub uid: u64,
    pub key: Option<&'a str>,
}

/// The tab a request runs on. With a key, the active tab is never used.
pub(super) fn resolve(tabs: &[OpenTab<'_>], active: Option<usize>, drawing: Option<&str>, key: Option<&str>) -> Result<usize, ErrorCode> {
    let named = drawing.and_then(|id| id.parse::<u64>().ok()).and_then(|uid| tabs.iter().position(|tab| tab.uid == uid));
    let Some(key) = key else {
        let index = match drawing {
            Some(_) => named,
            None => active.filter(|index| *index < tabs.len()),
        };
        return index.ok_or(ErrorCode::NoDrawing);
    };
    if let Some(index) = named.filter(|index| tabs.get(*index).is_some_and(|tab| tab.key == Some(key))) {
        return Ok(index);
    }
    let mut holders = tabs.iter().enumerate().filter(|(_, tab)| tab.key == Some(key)).map(|(index, _)| index);
    match (holders.next(), holders.next()) {
        (Some(index), None) => Ok(index),
        (Some(_), Some(_)) => Err(ErrorCode::AmbiguousDrawing),
        (None, _) => Err(ErrorCode::DrawingClosed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: &str = "0123456789abcdef0123456789abcdef";
    const Q: &str = "fedcba9876543210fedcba9876543210";

    fn tabs(list: &[(u64, &'static str)]) -> Vec<OpenTab<'static>> {
        list.iter().map(|&(uid, key)| OpenTab { uid, key: Some(key) }).collect()
    }

    #[test]
    fn the_named_tab_wins_while_it_holds_the_key() {
        assert_eq!(resolve(&tabs(&[(1, K), (2, K)]), None, Some("1"), Some(K)), Ok(0));
    }

    #[test]
    fn a_reopened_drawing_is_found_by_its_key() {
        assert_eq!(resolve(&tabs(&[(5, K)]), None, Some("1"), Some(K)), Ok(0));
    }

    #[test]
    fn the_named_tab_holding_another_drawing_is_not_used() {
        assert_eq!(resolve(&tabs(&[(1, Q)]), None, Some("1"), Some(K)), Err(ErrorCode::DrawingClosed));
    }

    #[test]
    fn two_copies_and_no_named_tab_are_ambiguous() {
        assert_eq!(resolve(&tabs(&[(2, K), (3, K)]), None, Some("1"), Some(K)), Err(ErrorCode::AmbiguousDrawing));
    }

    #[test]
    fn a_key_never_falls_back_to_the_active_tab() {
        assert_eq!(resolve(&tabs(&[(1, Q)]), Some(0), None, Some(K)), Err(ErrorCode::DrawingClosed));
    }

    #[test]
    fn without_a_key_the_active_tab_is_used_as_before() {
        let open = tabs(&[(1, K), (2, Q)]);
        assert_eq!(resolve(&open, Some(1), None, None), Ok(1));
        assert_eq!(resolve(&open, Some(1), Some("1"), None), Ok(0), "a named tab still wins");
        assert_eq!(resolve(&open, Some(1), Some("9"), None), Err(ErrorCode::NoDrawing), "a closed tab is not replaced by the active one");
        assert_eq!(resolve(&open, Some(1), Some("x1"), None), Err(ErrorCode::NoDrawing));
        assert_eq!(resolve(&open, None, None, None), Err(ErrorCode::NoDrawing));
        assert_eq!(resolve(&[], Some(0), None, None), Err(ErrorCode::NoDrawing));
    }
}
