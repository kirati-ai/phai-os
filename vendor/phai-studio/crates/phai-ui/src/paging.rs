//! The paging bar's numbers, the same on Windows and on the web (phai-web takes this file): how
//! many page number buttons, which pages they show, the rows a page offered.

/// The page number buttons a bar has unless told otherwise: the first, the last, and the pages
/// around the one shown, `...` between - as most web pages page.
pub const PAGE_BUTTONS: usize = 7;

/// What `n` page number buttons show for page `page` of `pages` (from 0): a page, or `None` for
/// `...`. Fewer than five: the pages around the one shown, no `...`.
pub fn page_slots(page: usize, pages: usize, n: usize) -> Vec<Option<usize>> {
    if n == 0 || pages == 0 {
        return vec![];
    }
    if pages <= n {
        return (0..pages).map(Some).collect();
    }
    if n < 5 {
        let start = page.saturating_sub(n / 2).min(pages - n);
        return (start..start + n).map(Some).collect();
    }
    let last = pages - 1;
    if page < n - 3 {
        // Near the start: 0 1 2 3 4 ... last.
        let mut v: Vec<Option<usize>> = (0..n - 2).map(Some).collect();
        v.push(None);
        v.push(Some(last));
        v
    } else if page >= pages - (n - 3) {
        // Near the end: 0 ... the last n-2.
        let mut v = vec![Some(0), None];
        v.extend((pages - (n - 2)..pages).map(Some));
        v
    } else {
        // In the middle: 0 ... around it ... last.
        let around = n - 4;
        let start = page - around / 2;
        let mut v = vec![Some(0), None];
        v.extend((start..start + around).map(Some));
        v.push(None);
        v.push(Some(last));
        v
    }
}

/// The rows a page offered.
pub const PAGE_SIZES: [usize; 6] = [25, 50, 100, 250, 500, 1000];

#[cfg(test)]
mod tests {
    use super::*;

    /// Seven page numbers: the first, the last, the pages around the one shown, ... between.
    #[test]
    fn page_number_slots() {
        let show = |page: usize, pages: usize, n: usize| page_slots(page, pages, n).iter().map(|s| s.map(|p| (p + 1).to_string()).unwrap_or("...".into())).collect::<Vec<_>>().join(" ");
        assert_eq!(show(0, 5, 7), "1 2 3 4 5", "every page when they fit");
        assert_eq!(show(0, 40, 7), "1 2 3 4 5 ... 40");
        assert_eq!(show(3, 40, 7), "1 2 3 4 5 ... 40");
        assert_eq!(show(4, 40, 7), "1 ... 4 5 6 ... 40");
        assert_eq!(show(20, 40, 7), "1 ... 20 21 22 ... 40");
        assert_eq!(show(36, 40, 7), "1 ... 36 37 38 39 40");
        assert_eq!(show(39, 40, 7), "1 ... 36 37 38 39 40");
        assert_eq!(show(20, 40, 9), "1 ... 19 20 21 22 23 ... 40");
        assert_eq!(show(20, 40, 3), "20 21 22", "fewer than five: around it, no ...");
        assert_eq!(show(0, 40, 0), "", "none: only the arrows");
        for pages in 1..60 {
            for page in 0..pages {
                for n in [5, 7, 9, 11] {
                    let v = page_slots(page, pages, n);
                    assert!(v.len() <= n, "{page} of {pages}, {n}: {v:?}");
                    assert!(v.contains(&Some(page)), "the page shown is there: {page} of {pages}, {n}: {v:?}");
                    assert!(v.contains(&Some(0)) && v.contains(&Some(pages - 1)), "the first and the last: {page} of {pages}, {n}");
                }
            }
        }
    }
}
