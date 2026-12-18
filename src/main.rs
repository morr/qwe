use bevy::app::{TaskPoolOptions, TaskPoolPlugin, TaskPoolThreadAssignmentPolicy};
use bevy::prelude::*;
use bevy::remote::{RemotePlugin, http::RemoteHttpPlugin};

use qwe::{
    camera, census, city, demon, determinism, dev, diagnostics, flags, frame_phases, human,
    loading, map, movement, navigation, portal, post, prefs, restart, rng, silhouette, sim_time,
    spatial, telemetry, ui,
};

fn main() {
    // всё окружение читается до первого плагина: значение флага, которое не
    // читается, валит запуск здесь — с именем флага и самим значением, — а не
    // там, где флаг впервые понадобится (сторону чанка читает фоновая нить)
    flags::read_all();
    dev::no_app_nap();
    let port = dev::brp_port();
    let mut app = App::new();
    app.insert_resource(ClearColor(Color::srgb(0.72, 0.71, 0.68)))
        .add_plugins(
            DefaultPlugins
                // A*-таскам по умолчанию достаётся 25% ядер (максимум 4) —
                // на высоких скоростях симуляции этого мало
                .set(TaskPoolPlugin {
                    task_pool_options: TaskPoolOptions {
                        async_compute: TaskPoolThreadAssignmentPolicy {
                            min_threads: 2,
                            max_threads: 8,
                            percent: 0.5,
                            on_thread_spawn: None,
                            on_thread_destroy: None,
                        },
                        ..default()
                    },
                })
                .set(ImagePlugin::default_nearest())
                // QWE_PERF_GPU_CUT=1 добавляет timestamp-фичи устройству
                // (gpu_cut.rs); без переменной — дефолтный RenderPlugin
                .set(dev::render_plugin())
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        // Порт в заголовке: два открытых окна qwe иначе не
                        // отличить, а `brp raise` наводится именно по окну
                        title: match port {
                            Some(port) => format!("qwe :{port}"),
                            None => "qwe (no brp)".to_string(),
                        },
                        position: WindowPosition::Automatic,
                        mode: bevy::window::WindowMode::Windowed,
                        present_mode: dev::perf_present_mode(),
                        resolution: dev::perf_window_resolution(),
                        ..default()
                    }),
                    ..default()
                })
                .set(bevy::log::LogPlugin {
                    level: bevy::log::Level::TRACE,
                    filter: format!("info,qwe=trace,{}=off", demon::TRANSITIONS),
                    ..default()
                }),
        )
        .add_plugins(RemotePlugin::default())
        .add_plugins((
            city::CityPlugin,
            rng::RngPlugin,
            determinism::DeterminismPlugin,
            // обе группы ниже стоят у лимита кортежа `Plugins` (15), поэтому
            // мир и косметика — двумя кортежами по восемь
            post::PostProcessPlugin,
            // атлас силуэтов — уровня процесса, как и seed: собирается один
            // раз в `Startup` и переживает любую смену мира
            silhouette::SilhouettePlugin,
        ))
        .add_plugins((
            loading::LoadingPlugin,
            camera::CameraPlugin,
            map::MapPlugin,
            navigation::NavigationPlugin,
            movement::MovementPlugin,
            portal::PortalPlugin,
            spatial::SpatialPlugin,
            telemetry::TelemetryPlugin,
        ))
        // мир живёт: перепись состояний, поведение видов, рестарт и скорость.
        // Кортеж выше стоял во всю длину `Plugins` (15) — перепись стала
        // шестнадцатой, и группа делится надвое
        .add_plugins((
            census::CensusPlugin,
            demon::DemonPlugin,
            human::HumanPlugin,
            restart::RestartPlugin,
            sim_time::SimTimePlugin,
            diagnostics::GameDiagnosticsPlugin,
            ui::UiPlugin,
            dev::DevPlugin,
        ))
        .add_plugins(frame_phases::FramePhasesPlugin)
        // кадр как значение — один счёт на кадр для всех шести гейтов
        // видимости; отдельным плагином, потому что его поднимает и стенд
        // толпы, которому `CameraPlugin` не нужен
        .add_plugins(camera::ViewportPlugin)
        // последним: на своей сборке читает реестр типов, а типы групп
        // настроек регистрируют плагины выше (см. src/prefs.rs)
        .add_plugins(prefs::PrefsPlugin)
        .add_plugins(ui::QuitOnEscPlugin);

    // Без свободного порта HTTP-сервер не поднимается вовсе: пусть отсутствие
    // BRP будет явным, а не сервером, который молча слушает не там.
    //
    // С Bevy 0.20 плагин поднимает и второй сервер — для render-субприложения,
    // на фиксированном порту 15703 (`DEFAULT_RENDER_PORT`): `with_port` его не
    // меняет, сеттера у 0.20.1 нет. Так что каждый запущенный `qwe` занимает
    // 15703, и мир по ту сторону — без игры: ни `Human`, ни ресурсов. Отсюда
    // агентский порт 15704 (`.claude/live-app.json`), а `brp alive` отличает
    // render-мир по расписанию `RenderGraph`.
    if let Some(port) = port {
        app.add_plugins(RemoteHttpPlugin::default().with_port(port));
    }

    // Порт в окружении задаёт только агент, себе отдельный от пользовательского
    // (см. `.claude/live-app-project.md`) — такой запуск помечен в углу экрана
    if flags::BRP_PORT.is_set() {
        app.insert_resource(ui::AgentBrpSession);
    }

    app.run();
}
