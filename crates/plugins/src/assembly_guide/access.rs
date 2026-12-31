use kelvin_engine::assembly::{Assembly, Role};
use kelvin_render::model3d::assembly::{Scene, Shot};

pub(super) fn accent(pixel: &[u8]) -> bool {
    pixel[0] > pixel[1].saturating_add(35) && pixel[1] > pixel[2].saturating_add(35)
}

pub(super) fn check(assembly: &Assembly, scene: &Scene, hidden: &[String], id: &str) -> Result<(), String> {
    let mut raised = assembly.clone();
    let mut below = false;
    if let Some(board) = raised.boards.iter_mut().find(|b| b.id == id) {
        board.pose.at[2] += 10000.;
    } else if let Some(item) = raised.things.iter_mut().find(|t| t.id == id) {
        if item.shape.is_none() || item.places.is_empty() || item.role == Role::Cable {
            return Ok(());
        }
        below = matches!(item.role, Role::Screw | Role::Insert | Role::Nut | Role::Washer)
            && item.places.iter().all(|p| p.turn_only([0., 0., 1.])[2] < -0.99);
        for pose in &mut item.places {
            pose.at[2] += if below { -10000. } else { 10000. };
        }
    } else {
        return Ok(());
    }
    let shot = Shot {
        size: (1024, 1024),
        tilt_degrees: if below { 180. } else { 0. },
        turn_degrees: 0.,
        hidden: hidden.to_vec(),
        marked: vec![id.to_string()],
        apart: 0.,
    };
    let lifted = scene.rgba(&raised, &shot)?;
    let installed = scene.rgba(assembly, &shot)?;
    let blocked = lifted.chunks_exact(4).zip(installed.chunks_exact(4)).filter(|(a, b)| accent(a) && !accent(b)).count();
    if blocked > 0 {
        let side = if below { "below" } else { "above" };
        return Err(format!(
            "Cannot fit {id} from {side}. Earlier parts cover {blocked} pixels of its footprint. Check the placement or assembly order."
        ));
    }
    Ok(())
}
