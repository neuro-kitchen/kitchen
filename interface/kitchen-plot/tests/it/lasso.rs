use kitchen_plot::interact::{Lasso, inside, nearest, rows_of, selected_of};
use kitchen_plot::model::layer::Points;
use kitchen_plot::{Chart, Ink, Layer, PointIndex, Range2, Rows};
use kitchen_scene::{EntityId, InstanceKey};

fn chart() -> Chart {
    let unit = Points::new(Ink::instance(4), vec![(1.0, 1.0), (5.0, 5.0), (9.0, 9.0)])
        .with_rows(Rows::of(None, vec![10, 11, 12]));
    let other = Points::new(Ink::Unsorted, vec![(5.2, 5.1)]);
    Chart::with_extent(vec![Layer::Points(unit), Layer::Points(other)], (0.0, 10.0), (0.0, 10.0), "", "")
}

#[test]
fn polygons_hold_what_is_inside() {
    let square = [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)];
    assert!(inside((1.0, 1.0), &square) && !inside((3.0, 1.0), &square));
    assert!(!inside((1.0, 1.0), &square[..2]));
}

#[test]
fn a_lasso_finds_its_points_and_their_rows() {
    let c = chart();
    let index = PointIndex::of(&c);
    assert_eq!(index.len(), 4);
    let mut l = Lasso::start((0.4, 0.4));
    for f in [(0.6, 0.4), (0.6, 0.6), (0.4, 0.6)] {
        l.extend(f);
    }
    assert!(l.is_closed());
    let hits = index.in_polygon(&l.polygon(&Range2::new((0.0, 10.0), (0.0, 10.0))));
    assert_eq!(hits.len(), 2, "the unit's middle point and the unsorted one");
    assert_eq!(rows_of(&c, &hits), vec![(None, 11), (None, 0)]);
    let entity = EntityId::new();
    let sel = selected_of(&c, &hits, entity);
    assert_eq!(sel.len(), 1);
    assert_eq!(sel[0].instance, Some(InstanceKey(4)));
}

#[test]
fn a_click_picks_the_nearest_point_nearby() {
    let index = PointIndex::of(&chart());
    let hit = nearest(&index, (8.8, 9.1), 0.5, 0.5).unwrap();
    assert_eq!((hit.layer, hit.index), (0, 2));
    assert!(nearest(&index, (3.0, 7.0), 0.5, 0.5).is_none());
}
