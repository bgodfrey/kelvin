pub mod arc_chord_params;
pub mod bezier_curves;
pub mod box2;
pub mod box2_minmax;
pub mod circle;
pub mod clipper;
#[cfg(any(test, feature = "kernel-oracle"))]
#[allow(dead_code)]
pub mod clipper_oracle;
#[cfg(any(test, feature = "kernel-oracle"))]
pub mod kernel_diff;
#[cfg(any(test, feature = "kernel-oracle"))]
pub mod kernel_fuzz;
pub mod convert_basic_shapes_to_polygon;
pub mod convex_hull;
pub mod corner_operations;
pub mod corner_strategy;
pub mod direction45;
pub mod distribute;
pub mod eda_angle;
pub mod ellipse;
pub mod ellipse_shape;
pub mod geometry_utils;
pub mod half_line;
pub mod intersection;
pub mod line;
pub mod matrix3x3;
pub mod md5_hash;
pub mod memo;
pub mod mmh3_hash;
pub mod nanoflann;
pub mod nearest;
pub mod op_trace;
pub mod oval;
pub mod point_shapes;
pub mod point_types;
pub mod poly_containment_index;
pub mod polygon_triangulation;
pub mod rectpack2d;
pub mod roundrect;
pub mod rtree;
pub mod seg;
pub mod shape;
pub mod shape_arc;
pub mod shape_circle;
pub mod shape_collisions;
pub mod shape_file_io;
pub mod shape_compound;
pub mod shape_index;
pub mod shape_index_list;
pub mod shape_line_chain;
pub mod shape_line_chain_base;
pub mod shape_nearest_points;
pub mod shape_poly_set;
pub mod shape_rect;
pub mod shape_segment;
pub mod shape_simple;
pub mod shape_utils;
pub mod stl_sort;
pub mod stl_unordered_map;
pub mod transform;
pub mod trigo;
pub mod util;
pub mod vector2d;
pub mod vector3;
pub mod vector_utils;
pub mod vertex_set;
pub mod xyz;

pub use vector2d::{V2, V2D, V2L};

pub const COORD_LIMIT: i32 = i32::MAX / 2;

#[cfg(test)]
mod tests;
