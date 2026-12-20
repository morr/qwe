//! Игровая половина мешера: три вершинных атрибута и укладка буферов
//! сборщика в `Mesh`. Сам сборщик — в крейте (`qwe_osm::meshing`): он копит
//! позиции, цвета и координаты фактуры, а здесь они становятся тем, что читает
//! GPU. Атрибуты остались в игре, потому что их читают материалы: вершина
//! раскладывается под конвейер конкретного шейдера.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, Mesh, MeshVertexAttribute, VertexFormat};
use bevy::render::render_resource::PrimitiveTopology;
use qwe_osm::meshing::MeshBuilder;

/// Локальные координаты ленты для шейдера поверхностей (`map::surface`); что в
/// них — у поля `ribbon` сборщика (`qwe_osm::meshing::MeshBuilder`).
///
/// Идентификатор — «высокий случайный», как велит документация
/// `MeshVertexAttribute`: он задаёт порядок атрибутов и не должен совпасть со
/// встроенными.
pub const ATTRIBUTE_RIBBON: MeshVertexAttribute =
    MeshVertexAttribute::new("Ribbon", 2_078_446_317, VertexFormat::Float32x4);

/// Рамка вершины для шейдера зданий (`map::buildings::material`); что в ней —
/// у поля `roof` сборщика. Идентификатор — «высокий случайный», как и у
/// [`ATTRIBUTE_RIBBON`].
pub const ATTRIBUTE_ROOF: MeshVertexAttribute =
    MeshVertexAttribute::new("Roof", 1_704_552_913, VertexFormat::Float32x4);

/// Координата вершины внутри своей кроны единичного радиуса — для шейдера крон
/// (`map::trees::canopy`), когда кроны слиты в один меш: у кроны-сущности эта
/// координата и есть позиция вершины в её собственном меше. Есть только у
/// мешей, собранных через `MeshBuilder::with_crown_coords`. Идентификатор —
/// «высокий случайный», как и у [`ATTRIBUTE_RIBBON`].
pub const ATTRIBUTE_CROWN: MeshVertexAttribute =
    MeshVertexAttribute::new("Crown", 1_391_207_551, VertexFormat::Float32x2);

/// Уложить буферы сборщика в `Mesh`: позиции, цвета, индексы и те координаты
/// фактуры, под которые сборщик был заведён.
pub fn build_mesh(builder: MeshBuilder) -> Mesh {
    let buffers = builder.into_buffers();
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, buffers.positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, buffers.colors);
    if let Some(ribbon) = buffers.ribbon {
        mesh.insert_attribute(ATTRIBUTE_RIBBON, ribbon);
    }
    if let Some(roof) = buffers.roof {
        mesh.insert_attribute(ATTRIBUTE_ROOF, roof);
    }
    if let Some(crown) = buffers.crown {
        mesh.insert_attribute(ATTRIBUTE_CROWN, crown);
    }
    mesh.insert_indices(Indices::U32(buffers.indices));
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::primitives::MeshAabb;
    use bevy::prelude::*;
    use qwe_osm::meshing::MeshBuilder;

    /// Меш несёт ровно те атрибуты, под которые сборщик был заведён: без
    /// фактуры — ни одного, с координатами поверхности — ленту, с рамками —
    /// кровлю, с координатами кроны — крону. Раскладка вершин должна сойтись с
    /// той, что ждёт материал, иначе он меш не примет.
    #[test]
    fn build_mesh_carries_the_attributes_the_builder_was_started_with() {
        let triangle = [Vec2::ZERO, Vec2::new(4.0, 0.0), Vec2::new(4.0, 4.0)];
        let mut plain = MeshBuilder::default();
        plain.push_polygon(&triangle, &[], LinearRgba::WHITE);
        let mesh = build_mesh(plain);
        assert!(!mesh.contains_attribute(ATTRIBUTE_RIBBON));
        assert!(!mesh.contains_attribute(ATTRIBUTE_ROOF));
        assert!(!mesh.contains_attribute(ATTRIBUTE_CROWN));

        let mut surface = MeshBuilder::with_surface_coords();
        surface.push_polygon(&triangle, &[], LinearRgba::WHITE);
        let mesh = build_mesh(surface);
        assert!(mesh.contains_attribute(ATTRIBUTE_RIBBON));
        assert!(!mesh.contains_attribute(ATTRIBUTE_ROOF));

        let mut roofed = MeshBuilder::with_roof_coords();
        roofed.push_polygon(&triangle, &[], LinearRgba::WHITE);
        assert!(build_mesh(roofed).contains_attribute(ATTRIBUTE_ROOF));

        let mut crowned = MeshBuilder::with_crown_coords();
        crowned.push_polygon(&triangle, &[], LinearRgba::WHITE);
        assert!(build_mesh(crowned).contains_attribute(ATTRIBUTE_CROWN));
    }

    /// Меш с вершиной вне чисел получает габарит-`inf`: движок складывает
    /// его `min`/`max` по вершинам как есть и не-число из меша не вычищает —
    /// значит единственная дверь по-прежнему у потребителя, до `push_quad`.
    /// Гигантская конечная вершина даёт конечный габарит. Слои карты —
    /// `Mesh2d`, их `calculate_bounds` не обходит; это ответ на вопрос «а
    /// если бы обходил». Пин статус-кво.
    #[test]
    fn aabb_of_a_mesh_with_a_vertex_that_is_not_a_number() {
        let mut broken = MeshBuilder::default();
        broken.push_quad(
            [
                Vec2::ZERO,
                Vec2::new(f32::NAN, 0.0),
                Vec2::new(f32::INFINITY, 4.0),
                Vec2::new(0.0, 4.0),
            ],
            LinearRgba::WHITE,
        );
        let aabb = build_mesh(broken).get_aabb();
        assert!(
            aabb.is_some_and(|a| !a.half_extents.is_finite()),
            "{aabb:?}"
        );

        // гигантская, но конечная вершина — конечный габарит
        let mut far = MeshBuilder::default();
        far.push_triangle(
            [
                Vec2::splat(1.0e30),
                Vec2::new(1.0e30, 1.0),
                Vec2::new(1.0, 1.0e30),
            ],
            LinearRgba::WHITE,
        );
        let aabb = build_mesh(far).get_aabb();
        assert!(aabb.is_some_and(|a| a.center.is_finite() && a.half_extents.is_finite()));
    }
}
