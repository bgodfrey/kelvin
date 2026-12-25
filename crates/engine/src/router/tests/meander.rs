use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::router::pns_item::{ItemRef, NetHandle, ANY_T};
use crate::router::pns_line::Line;
use crate::router::pns_meander::{MeanderSettings, MeanderShape, MeanderType, MeanderedLine};
use crate::router::pns_meander_placer_base::MeanderPlacerBase;
use crate::router::pns_node::World;
use crate::settings::layer_ids::F_CU;

use super::fixtures::{line, segment, world};
use super::mocks::MockRuleResolver;

const WIDTH: i32 = 200000;
const CLEARANCE: i32 = 200000;

struct MockMeanderPlacer<'w, 'r> {
    settings: MeanderSettings,
    clearance: i32,
    world: &'w World<'r>,
    origin_line: Line,
}

impl MeanderPlacerBase for MockMeanderPlacer<'_, '_> {
    fn meander_settings(&self) -> &MeanderSettings {
        &self.settings
    }

    fn update_settings(&mut self, settings: &MeanderSettings) {
        self.settings = settings.clone();
    }

    fn clearance(&self) -> i32 {
        self.clearance
    }

    fn check_fit(&self, result: &MeanderedLine, shape: &MeanderShape) -> bool {
        let l = Line::from_base(&self.origin_line, shape.cline(0).clone());
        if self.world.check_colliding(World::ROOT, ItemRef::from(&l), ANY_T).is_some() {
            return false;
        }
        let clearance = shape.width() + self.settings.spacing;
        result.check_self_intersections(shape, clearance)
    }
}

fn placer<'w, 'r>(world: &'w World<'r>, settings: MeanderSettings) -> MockMeanderPlacer<'w, 'r> {
    MockMeanderPlacer { settings, clearance: CLEARANCE, world, origin_line: line(&[(0, 0), (10000000, 0)], WIDTH) }
}

fn base() -> Seg {
    Seg::new(V2::new(0, 0), V2::new(10000000, 0))
}

fn extremes(chain: &ShapeLineChain) -> (i32, i32, i32, i32) {
    let pts: Vec<V2> = (0..chain.point_count()).map(|i| chain.cpoint(i)).collect();
    (
        pts.iter().map(|p| p.x).min().unwrap(),
        pts.iter().map(|p| p.y).min().unwrap(),
        pts.iter().map(|p| p.x).max().unwrap(),
        pts.iter().map(|p| p.y).max().unwrap(),
    )
}

fn fit(placer: &MockMeanderPlacer<'_, '_>, type_: MeanderType, side: bool) -> Option<MeanderShape> {
    let mut m = MeanderShape::new(WIDTH, false);
    let result = MeanderedLine::new(false);
    m.fit(placer, &result, type_, &base(), V2::ZERO, side).then_some(m)
}

#[test]
fn meander_shape_fit_single_round() {
    let resolver = MockRuleResolver::default();
    let world = world(&resolver);
    let placer = placer(&world, MeanderSettings::default());

    let m = fit(&placer, MeanderType::Single, false).unwrap();
    assert_eq!(m.type_(), MeanderType::Single);
    assert_eq!(m.amplitude(), 1000000);
    assert_eq!(m.cline(0).cpoint(0), V2::new(0, 0));
    assert_eq!(m.cline(0).clast_point(), V2::new(1200000, 0));
    assert_eq!(extremes(m.cline(0)), (0, 0, 1200000, 1000000));
    assert_eq!(m.cline(0).arc_count(), 4);
    assert_eq!(*m.base_segment(), Seg::new(V2::new(0, 0), V2::new(1200000, 0)));
    assert_eq!(m.baseline_length(), 1200000);

    let mirrored = fit(&placer, MeanderType::Single, true).unwrap();
    assert_eq!(extremes(mirrored.cline(0)), (0, -1000000, 1200000, 0));
}

#[test]
fn meander_shape_fit_single_chamfer() {
    let resolver = MockRuleResolver::default();
    let world = world(&resolver);
    let settings = MeanderSettings { corner_style: crate::router::pns_meander::MeanderStyle::Chamfer, ..MeanderSettings::default() };
    let placer = placer(&world, settings);

    let m = fit(&placer, MeanderType::Single, false).unwrap();
    assert_eq!(m.amplitude(), 1000000);
    assert_eq!(m.cline(0).arc_count(), 0);
    let pts: Vec<(i32, i32)> = (0..m.cline(0).point_count()).map(|i| m.cline(0).cpoint(i)).map(|p| (p.x, p.y)).collect();
    assert_eq!(
        pts,
        vec![
            (0, 0),
            (240000, 240000),
            (240000, 760000),
            (480000, 1000000),
            (600000, 1000000),
            (840000, 760000),
            (840000, 240000),
            (1080000, 0),
            (1200000, 0),
        ]
    );
}

#[test]
fn meander_shape_fit_each_type() {
    let resolver = MockRuleResolver::default();
    let world = world(&resolver);
    let placer = placer(&world, MeanderSettings::default());

    for (type_, fitted, end, max_x) in [
        (MeanderType::Start, MeanderType::Start, 840000, 840000),
        (MeanderType::Turn, MeanderType::Turn, 600000, 600000),
        (MeanderType::Finish, MeanderType::Finish, 960000, 960000),
        (MeanderType::CheckStart, MeanderType::Start, 840000, 840000),
        (MeanderType::CheckFinish, MeanderType::Turn, 600000, 600000),
    ] {
        let m = fit(&placer, type_, false).unwrap();
        assert_eq!(m.type_(), fitted, "{type_:?}");
        assert_eq!(m.amplitude(), 1000000, "{type_:?}");
        assert_eq!(m.end(), V2::new(end, 0), "{type_:?}");
        assert_eq!(extremes(m.cline(0)), (0, 0, max_x, 1000000), "{type_:?}");
    }
}

#[test]
fn meander_shape_make_empty() {
    let resolver = MockRuleResolver::default();
    let world = world(&resolver);
    let placer = placer(&world, MeanderSettings::default());

    let mut m = fit(&placer, MeanderType::Single, false).unwrap();
    m.make_empty(&placer);
    assert_eq!(m.type_(), MeanderType::Empty);
    assert_eq!(m.amplitude(), 0);
    assert_eq!(m.cline(0).point_count(), 2);
    assert_eq!(m.cline(0).cpoint(0), V2::new(0, 0));
    assert_eq!(m.cline(0).clast_point(), V2::new(1200000, 0));
}

#[test]
fn meander_shape_fit_amplitude_limits() {
    let resolver = MockRuleResolver::default();
    let world = world(&resolver);

    let p = placer(&world, MeanderSettings { max_amplitude: 500000, ..MeanderSettings::default() });
    let m = fit(&p, MeanderType::Single, false).unwrap();
    assert_eq!(m.amplitude(), 500000);
    assert_eq!(extremes(m.cline(0)).3, 500000);

    let p = placer(&world, MeanderSettings { max_amplitude: 100000, ..MeanderSettings::default() });
    let m = fit(&p, MeanderType::Single, false).unwrap();
    assert_eq!(m.min_amplitude(&p), 200000);
    assert_eq!(m.amplitude(), 200000);
    assert_eq!(extremes(m.cline(0)), (0, 0, 1200000, 200000));
}

#[test]
fn meander_shape_fit_spacing_limits() {
    let resolver = MockRuleResolver::default();
    let world = world(&resolver);

    let p = placer(&world, MeanderSettings { spacing: 300000, ..MeanderSettings::default() });
    let m = fit(&p, MeanderType::Single, false).unwrap();
    assert_eq!(m.cline(0).clast_point(), V2::new(800000, 0));

    let mut p = placer(&world, MeanderSettings { spacing: 300000, ..MeanderSettings::default() });
    p.clearance = 500000;
    let m = fit(&p, MeanderType::Single, false).unwrap();
    assert_eq!(m.cline(0).clast_point(), V2::new(1400000, 0));
}

#[test]
fn meander_shape_fit_lowers_amplitude_under_obstacle() {
    let resolver = MockRuleResolver::default();
    let mut world = world(&resolver);
    world.add_segment(World::ROOT, segment((-1000000, 820000), (3000000, 820000), F_CU, NetHandle(2), WIDTH), false).unwrap();
    let placer = placer(&world, MeanderSettings::default());

    let m = fit(&placer, MeanderType::Single, false).unwrap();
    assert_eq!(m.amplitude(), 400000);
    assert_eq!(extremes(m.cline(0)).3, 400000);

    let mirrored = fit(&placer, MeanderType::Single, true).unwrap();
    assert_eq!(mirrored.amplitude(), 1000000);
}

#[test]
fn meander_shape_fit_rejected_next_to_obstacle() {
    let resolver = MockRuleResolver::default();
    let mut world = world(&resolver);
    world.add_segment(World::ROOT, segment((-1000000, 500000), (3000000, 500000), F_CU, NetHandle(2), WIDTH), false).unwrap();
    let placer = placer(&world, MeanderSettings::default());

    assert!(fit(&placer, MeanderType::Single, false).is_none());
    assert!(fit(&placer, MeanderType::CheckStart, false).is_none());
    assert!(fit(&placer, MeanderType::Single, true).is_some());
}

#[test]
fn meandered_line_meander_segment_straight() {
    let resolver = MockRuleResolver::default();
    let world = world(&resolver);
    let mut placer = placer(&world, MeanderSettings::default());

    let mut result = MeanderedLine::new(false);
    result.set_width(WIDTH);
    let base = Seg::new(V2::new(0, 0), V2::new(5000000, 0));
    result.meander_segment(&mut placer, &base, false, 0);

    let summary: Vec<(MeanderType, bool, i32)> = result.meanders.iter().map(|m| (m.type_(), m.side(), m.end().x)).collect();
    assert_eq!(
        summary,
        vec![
            (MeanderType::Corner, false, 0),
            (MeanderType::Start, false, 840000),
            (MeanderType::Turn, true, 1440000),
            (MeanderType::Turn, false, 2040000),
            (MeanderType::Turn, true, 2640000),
            (MeanderType::Turn, false, 3240000),
            (MeanderType::Finish, true, 4200000),
            (MeanderType::Corner, false, 5000000),
        ]
    );
    assert_eq!(placer.settings.initial_side, MeanderSettings::default().initial_side);
}
