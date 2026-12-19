use bevy::input::InputPlugin;
use bevy::prelude::*;
use bevy::state::app::StatesPlugin;
use bevy::state::state::NextState;

use super::*;

const USER_AT: Vec2 = Vec2::new(100.0, 200.0);
const USER_ZOOM: f32 = 2.0;
const FIRST_ZOOM: f32 = 0.5;
const SECOND_ZOOM: f32 = 1.0;

/// Стойка без рендера: камера пользователя с настоящим `pan_controller` и
/// настоящий `DevPlugin` — наблюдатель события и `capture_offscreen` в `Update`.
/// `InputPlugin` нужен гейту F12 (`ButtonInput`), иначе системы `Update` стойки
/// невалидны — тот же приём, что `restart.rs::tests::stand`.
fn stand() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, InputPlugin, StatesPlugin))
        .insert_state(AppState::Playing)
        .set_error_handler(bevy::ecs::error::warn)
        .init_resource::<Assets<Image>>()
        .init_resource::<crate::post::Antialias>()
        .add_plugins(DevPlugin);
    app.world_mut().register_component::<Screenshot>();
    app.world_mut().spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection::default_2d()),
        Transform::from_translation(USER_AT.extend(0.0)).with_scale(Vec3::splat(USER_ZOOM)),
        crate::camera::pan_controller(USER_ZOOM),
    ));
    app
}

/// (`zoom_factor`, масштаб трансформа, позиция) камеры пользователя.
fn user_camera(world: &World) -> (f32, f32, Vec3) {
    let (transform, controller) = world
        .try_query_filtered::<(&Transform, &PanCamera), With<Camera2d>>()
        .expect("запрос камеры пользователя")
        .iter(world)
        .next()
        .expect("камера пользователя одна");
    (
        controller.zoom_factor,
        transform.scale.x,
        transform.translation,
    )
}

/// Живые камеры снимка.
fn shots_alive(world: &World) -> usize {
    world
        .try_query_filtered::<Entity, With<OffscreenCamera>>()
        .expect("запрос камеры снимка")
        .iter(world)
        .count()
}

/// Заказан ли снимок (`Screenshot` на сущности).
fn screenshot_queued(world: &World) -> bool {
    world
        .try_query_filtered::<Entity, With<Screenshot>>()
        .expect("запрос снимка")
        .iter(world)
        .next()
        .is_some()
}

/// Снимок с другим зумом переставляет зум камеры пользователя самим событием и
/// держит его, пока жива камера снимка: пять `Update` прогрева, на шестом
/// (`WARMUP_FRAMES`) заказан снимок, седьмой возвращает зум и убирает камеру.
#[test]
fn a_differing_zoom_moves_the_user_camera_and_comes_back_with_the_shot_camera() {
    let mut app = stand();
    let before = user_camera(app.world());
    app.world_mut().trigger(OffscreenShotEvent {
        zoom: Some(FIRST_ZOOM),
        ..default()
    });
    for frame in 1..WARMUP_FRAMES {
        app.update();
        assert_eq!(
            user_camera(app.world()).0,
            FIRST_ZOOM,
            "кадр {frame}: зум вернулся до снимка"
        );
        assert_eq!(
            shots_alive(app.world()),
            1,
            "кадр {frame}: камера снимка ушла до снимка"
        );
        assert!(
            !screenshot_queued(app.world()),
            "кадр {frame}: снимок заказан раньше шестого кадра"
        );
    }
    app.update();
    assert!(
        screenshot_queued(app.world()),
        "на кадре {WARMUP_FRAMES} снимок не заказан"
    );
    assert_eq!(
        shots_alive(app.world()),
        1,
        "камера снимка ушла в кадре снимка"
    );
    assert_eq!(
        user_camera(app.world()).0,
        FIRST_ZOOM,
        "зум вернулся в кадре снимка"
    );

    app.update();
    assert_eq!(
        shots_alive(app.world()),
        0,
        "камера снимка пережила кадр после снимка"
    );
    assert_eq!(
        user_camera(app.world()),
        before,
        "после снимка камера пользователя не та, что до"
    );
}

/// Тот же зум — переставлять нечего: камеру пользователя не трогают ни событие
/// без `zoom`, ни событие с зумом камеры, даже два подряд в одном окне.
#[test]
fn the_same_zoom_leaves_the_user_camera_alone() {
    let mut app = stand();
    let before = user_camera(app.world());
    app.world_mut().trigger(OffscreenShotEvent::default());
    app.world_mut().trigger(OffscreenShotEvent {
        zoom: Some(USER_ZOOM),
        ..default()
    });

    for frame in 1..=WARMUP_FRAMES {
        app.update();
        assert_eq!(
            user_camera(app.world()),
            before,
            "кадр {frame}: зум камеры пользователя поехал"
        );
        assert_eq!(
            shots_alive(app.world()),
            2,
            "кадр {frame}: стойка слепа — камеры не встали"
        );
    }
    app.update();
    assert_eq!(
        shots_alive(app.world()),
        0,
        "камеры снимка пережили свой седьмой кадр"
    );
}

/// Камера снимка — не сущность мира: без `DespawnOnExit(Playing)` она переживает
/// уход из `Playing`, и снимок, взятый перед сменой города, всё равно возвращает
/// зум своим седьмым `Update`.
#[test]
fn a_shot_outlives_the_playing_exit_and_still_puts_the_zoom_back() {
    let mut app = stand();
    let before = user_camera(app.world());
    let scene = app.world_mut().spawn(DespawnOnExit(AppState::Playing)).id();
    app.world_mut().trigger(OffscreenShotEvent {
        zoom: Some(FIRST_ZOOM),
        ..default()
    });
    for _ in 0..2 {
        app.update();
    }
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Loading);
    app.update();
    app.update(); // переход вступил — сцена ушла
    assert!(
        !app.world().entities().contains(scene),
        "сцена пережила уход из Playing — стойка слепа"
    );
    assert_eq!(
        shots_alive(app.world()),
        1,
        "камера снимка ушла вместе со сценой"
    );
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(
        shots_alive(app.world()),
        0,
        "камера снимка пережила свой седьмой кадр"
    );
    assert_eq!(
        user_camera(app.world()),
        before,
        "зум не вернулся после ухода из Playing"
    );
}

/// Статус-кво, известная дыра («Guard перекрывающихся offscreen-выстрелов»,
/// `docs/deepening-plan.md`): зум «обратно» читается с камеры пользователя в
/// кадре события, и второй снимок внутри окна первого наследует зум первого.
/// Переворачивать вместе со стражем, не раньше.
#[test]
fn an_overlapping_shot_inherits_the_first_shots_zoom_as_its_way_back() {
    let mut app = stand();
    app.world_mut().trigger(OffscreenShotEvent {
        zoom: Some(FIRST_ZOOM),
        ..default()
    });
    for _ in 0..3 {
        app.update();
    }
    app.world_mut().trigger(OffscreenShotEvent {
        zoom: Some(SECOND_ZOOM),
        ..default()
    });
    for _ in 0..4 {
        app.update(); // кадры 4–7: седьмой первой камеры
    }
    assert_eq!(
        shots_alive(app.world()),
        1,
        "первая камера не ушла своим седьмым кадром"
    );
    assert_eq!(
        user_camera(app.world()).0,
        USER_ZOOM,
        "первый снимок не вернул зум"
    );
    for _ in 0..3 {
        app.update(); // кадры 8–10: седьмой второй камеры
    }
    assert_eq!(
        shots_alive(app.world()),
        0,
        "вторая камера пережила свой седьмой кадр"
    );
    assert_eq!(
        user_camera(app.world()).0,
        FIRST_ZOOM,
        "второй снимок вернул не зум первого — страж встал: переворачивать пин вместе с ним"
    );
}
