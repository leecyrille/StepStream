use super::*;

fn board(n: usize, me: Option<usize>, friends: &[usize]) -> Vec<Entry> {
    (0..n)
        .map(|i| Entry {
            rank: i as u32 + 1,
            me: Some(i) == me,
            friend: friends.contains(&i),
            ..Entry::default()
        })
        .collect()
}

fn keeps(n: usize, me: Option<usize>, friends: &[usize]) -> Vec<usize> {
    kept(&board(n, me, friends).iter().collect::<Vec<_>>())
}

#[test]
fn you_and_the_nearest_friends_stay_in_view() {
    assert_eq!(keeps(30, Some(20), &[2, 9, 25, 28]), [9, 20, 25]);
    assert_eq!(keeps(30, Some(0), &[]), [0]);
    assert_eq!(keeps(30, None, &[4, 7, 9]), [4, 7]);
    assert!(keeps(0, None, &[]).is_empty());
}

#[test]
fn ten_players_show_beside_those_kept() {
    // At the top: 1 to 10, then the three further down in their order.
    let v = layout(40, &[18, 20, 25], 0);
    let places = |v: &[(usize, usize)]| {
        let mut on = [None; LINES];
        for (i, at) in v {
            on[*at] = Some(*i);
        }
        on.map(Option::unwrap)
    };
    assert_eq!(places(&v), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 18, 20, 25]);
    // At the end they are above.
    let v = places(&layout(40, &[3, 5, 25], 39));
    assert_eq!(v[..3], [3, 5, 25]);
    assert_eq!(v[12], 39);
    // The chosen line is never under one that is kept.
    for line in 0..40 {
        let v = places(&layout(40, &[3, 5, 25], line));
        assert!(v.contains(&line), "{line}: {v:?}");
    }
    // A short ranking shows as it is.
    let v = layout(4, &[1, 2], 3);
    assert_eq!(v.iter().filter(|(i, at)| i == at).count(), 4);
}

#[test]
fn menu_rows_wrap() {
    assert_eq!(step(&[1, 2, 3], 1, -1), 3);
    assert_eq!(step(&[1, 2, 3], 3, 1), 1);
    assert_eq!(step(&[1, 2, 3], 9, 1), 1);
}
