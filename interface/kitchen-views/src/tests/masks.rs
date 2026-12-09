use crate::frame_view::overlays::masks::outlines;

#[test]
fn a_square_label_has_four_merged_edges() {
    // A 2 × 2 square of label 7 inside a 4 × 4 background
    let mut m = vec![0u32; 16];
    for (x, y) in [(1, 1), (2, 1), (1, 2), (2, 2)] {
        m[y * 4 + x] = 7;
    }
    let o = outlines(&m, 4, 4);
    assert_eq!(o.len(), 1);
    let (label, segs) = &o[0];
    assert_eq!(*label, 7);
    assert_eq!(segs.len(), 4, "{segs:?}");
    let total: f32 = segs.iter().map(|[a, b]| (b.0 - a.0).abs() + (b.1 - a.1).abs()).sum();
    assert_eq!(total, 8.0);
}

#[test]
fn neighbouring_labels_share_their_edge_once() {
    let m = vec![1u32, 2];
    let o = outlines(&m, 2, 1);
    let edges: usize = o.iter().map(|(_, s)| s.len()).sum();
    // Around both: top and bottom of each pixel (merged per label), the outer sides, the middle once
    assert_eq!(edges, 7);
}
