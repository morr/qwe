//! Въезд дороги в мир одним хвостом: три вызывающих — вход в мир
//! ([`spawn_map`](crate::map::spawn::spawn_map)), пересборка по стилю
//! ([`rebuild_roads`](super::rebuild_roads)) и достройка ступени
//! ([`show_road_steps`](super::show_road_steps)) — отдают сборку и сколько её
//! в руках, остальное делает дверь. Каких слоёв в сборке сколько, где общие,
//! где краска, а где ступенезависимое, знает модуль, а не флаг вызывающего —
//! краска не может выехать дважды, как это было до сплита (f4b2d7c9), ни
//! какой комбинацией аргументов.

use bevy::prelude::*;

use super::{
    DrawnPieces, RoadLayerTag, RoadStepsBuild, StepRoadBuild, ruts::RutLines,
    spawn_road_common_layers, spawn_road_meshes, tram_lay::TramTracks,
};
use crate::map::surface::LayerMaterials;

/// Сколько сборки въезд принимает в руках у вызывающего: от этого зависит,
/// что из [`RoadStepsBuild`] встанет в мир.
#[derive(Clone, Copy)]
pub enum RoadHanded {
    /// Все ступени: вход в мир — поток загрузки собрал обе
    /// (`map/prepare.rs`), мир свежий.
    AllSteps,
    /// Одна ступень, она же текущая: пересборка по стилю, форме или солнцу —
    /// общие слои и краска при ней.
    CurrentStep,
    /// Недостающая ступень с её индексом: достройка на пересечении порога.
    /// Общие слои и краска сборки выбрасываются — они уже стоят в мире от
    /// входа или пересборки, и побочные выходы записала та сборка: колея и
    /// пути трамвая от ступени обочины не зависят, а отрисованные куски
    /// отвечают последней полной сборкой — так их и читает семантический
    /// индекс (`brp probe`).
    MissingStep(usize),
}

/// Что въезд заменяет в мире.
#[derive(Clone, Copy)]
pub enum RoadReplace {
    /// Ничего: мир свежий или общий набор уже стоит.
    Nothing,
    /// Всё с [`RoadLayerTag`] — общие слои, краску и ступени: пересборка.
    AllRoadLayers,
}

/// Въезд дороги в мир одним хвостом — форма `trees::adopt_trees` и
/// `buildings::spawn_building_meshes`: вызывающий отдаёт сборку, сколько её
/// в руках ([`RoadHanded`]) и что она заменяет ([`RoadReplace`]); внутрь
/// уходят побочные ресурсы текущей ступени (колея, пути трамвая, отрисованные
/// куски), общие слои, краска, разрез на куски, `LodStep`, видимость и отчёт.
/// Двери нижнего уровня ([`spawn_road_common_layers`], [`spawn_road_meshes`])
/// остаются витрине `examples/demos/roads` и самой этой двери.
///
/// `verge_index` — ступень обочины, которая сейчас под камеру: её слои видны,
/// её побочные выходы становятся ресурсами; у остальных ступеней они
/// выбрасываются.
#[allow(clippy::too_many_arguments)]
pub fn adopt_road_build(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &LayerMaterials,
    existing: &Query<Entity, With<RoadLayerTag>>,
    build: RoadStepsBuild,
    handed: RoadHanded,
    replace: RoadReplace,
    verge_index: usize,
) {
    // достройка — не полная сборка: у неё только ступень, остальное выбрасывается
    let full = !matches!(handed, RoadHanded::MissingStep(_));
    if matches!(replace, RoadReplace::AllRoadLayers) {
        for entity in existing.iter() {
            commands.entity(entity).despawn();
        }
    }
    let RoadStepsBuild {
        common,
        paint,
        steps,
    } = build;
    if full {
        spawn_road_common_layers(commands, meshes, materials, common, paint);
    }
    let steps = match handed {
        RoadHanded::AllSteps => steps.into_iter().enumerate().collect::<Vec<_>>(),
        RoadHanded::CurrentStep => vec![(verge_index, one_step(steps, "пересборка"))],
        RoadHanded::MissingStep(step) => vec![(step, one_step(steps, "достройка"))],
    };
    for (
        step,
        StepRoadBuild {
            layers,
            report,
            ruts,
            tram,
            pieces,
        },
    ) in steps
    {
        let current = step == verge_index;
        if current && full {
            // линии колеи — ресурсом: по нему строится оверлей колеи; пути
            // трамвая — по ним пересобирается слой трамвая; отрисованные
            // куски — по ним отвечает семантический индекс
            if matches!(handed, RoadHanded::AllSteps) {
                // вход в мир — безусловно: оверлей колеи входит в мир только
                // этим сигналом, сцена ушла по `DespawnOnExit`, а значение
                // может совпасть (тот же город под другим navtile)
                commands.insert_resource(ruts);
                commands.insert_resource(tram);
            } else {
                // пересборка — только по изменению: оба читателя стоят на
                // `resource_changed`, их меш — функция значения; равное
                // значение значило пустую пересборку и строку в лог
                commands.queue(move |world: &mut World| {
                    if world.get_resource::<RutLines>() != Some(&ruts) {
                        world.insert_resource(ruts);
                    }
                    if world.get_resource::<TramTracks>() != Some(&tram) {
                        world.insert_resource(tram);
                    }
                });
            }
            commands.insert_resource(DrawnPieces(pieces));
        }
        spawn_road_meshes(commands, meshes, materials, (layers, report), step, current);
    }
}

/// Единственная ступень сборки: пересборка и достройка зовут сплит-дверь
/// ровно на одну ступень (`build_roads_steps` на одном `VergeZoomBucket`).
fn one_step(mut steps: Vec<StepRoadBuild>, what: &'static str) -> StepRoadBuild {
    assert!(
        steps.len() == 1,
        "{what}: сборка несёт {} ступеней вместо одной",
        steps.len()
    );
    steps.pop().expect("ступень проверена выше")
}
