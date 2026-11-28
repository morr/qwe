use super::*;
use bevy::ecs::system::RunSystemOnce;

/// Таблица из трёх ступеней — достаточно, чтобы увидеть все три исхода
/// выбора: до первой границы, между границами и за последней.
enum Three {}

impl ZoomLods for Three {
    fn max_zooms() -> impl Iterator<Item = f32> {
        [1.0, 2.0, f32::INFINITY].into_iter()
    }
}

/// Зум ровно на границе попадает в верхнюю ступень, а за последней границей
/// остаётся последняя.
#[test]
fn bucket_is_the_first_lod_above_the_zoom() {
    assert_eq!(ZoomBucket::<Three>::for_zoom(0.0).index, 0);
    assert_eq!(ZoomBucket::<Three>::for_zoom(0.5).index, 0);
    assert_eq!(ZoomBucket::<Three>::for_zoom(1.0).index, 1);
    assert_eq!(ZoomBucket::<Three>::for_zoom(1.5).index, 1);
    assert_eq!(ZoomBucket::<Three>::for_zoom(2.0).index, 2);
    assert_eq!(ZoomBucket::<Three>::for_zoom(1e9).index, 2);
}

/// Ступени равны по индексу — `set_if_neq` в [`update_zoom_bucket`] держится
/// на этом.
#[test]
fn buckets_compare_by_index() {
    assert_eq!(
        ZoomBucket::<Three>::for_zoom(0.5),
        ZoomBucket::<Three>::for_zoom(0.9)
    );
    assert_ne!(
        ZoomBucket::<Three>::for_zoom(0.5),
        ZoomBucket::<Three>::for_zoom(1.0)
    );
}

/// `show_lod_layers` красит видимость по ступени: видна ровно та, чей индекс
/// равен индексу бакета, остальные погашены. Сущности заходят с неверной
/// видимостью — система правит её каждый кадр, идемпотентно.
#[test]
fn lod_layers_show_the_current_step() {
    let mut world = World::new();
    let ids: Vec<Entity> = [0usize, 1, 2]
        .into_iter()
        .map(|step| world.spawn((LodStep(step), Visibility::Hidden)).id())
        .collect();

    for bucket in 0..=2usize {
        world.insert_resource(ZoomBucket::<Three>::at(bucket));
        world.run_system_once(show_lod_layers::<Three, ()>).unwrap();
        for (step, &id) in [0usize, 1, 2].into_iter().zip(&ids) {
            assert_eq!(
                world.get::<Visibility>(id).copied(),
                Some(if step == bucket {
                    Visibility::Visible
                } else {
                    Visibility::Hidden
                }),
                "ступень {step} при бакете {bucket}"
            );
        }
    }
}
