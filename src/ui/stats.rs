//! Прогон: живые счётчики в HUD и вкладка Sim.
//!
//! Счётчики — сколько пешек ещё живо, сколько демонов ходит по городу, сколько
//! душ съедено — стоят **поверх карты**, а не во вкладке: за ними смотрят
//! непрерывно. До них эти числа жили только в BRP (`count Human`,
//! `res get Telemetry`), то есть смотреть на симуляцию без агентского клиента
//! рядом было нечем.
//!
//! Вкладка Sim — три секции: World (seed и детерминизм — свойства мира целиком),
//! Demon (`DemonStyle`: кап, интервал спавна, скорость и надбавка на бросок;
//! `HordeStyle`: волны орды — размер, затишье, порция выпуска) и
//! Human (`HumanStyle`: разброс личных скоростей).

use bevy::feathers::theme::{ThemeBackgroundColor, ThemeTextColor};
use bevy::feathers::tokens;
use bevy::input::common_conditions::input_just_pressed;
use bevy::input_focus::InputFocus;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle, TextEdit};
use bevy::ui_widgets::{Activate, TextInput};
use rand::RngExt;

use super::knob::{AddKnobsExt, CycleBinding, SliderBinding, spawn_cycle_row, spawn_knob};
use super::rows::{ROW_LEFT_PX, on_off};
use super::shell::{SectionSlot, SettingsPanes, SettingsTab, spawn_section};
use super::{
    UiBuildSet, panel_background, panel_block_background, panel_title, row_label, row_value,
};
use crate::census::Census;
use crate::demon::{
    DEMON_CAP_MAX, DEMON_CAP_MIN, DEMON_CAP_STEP, DEMON_LUNGE_BOOST_MAX, DEMON_LUNGE_BOOST_MIN,
    DEMON_LUNGE_BOOST_STEP, DEMON_SPAWN_INTERVAL_MAX, DEMON_SPAWN_INTERVAL_MIN,
    DEMON_SPAWN_INTERVAL_STEP, DEMON_SPEED_FACTOR_MAX, DEMON_SPEED_FACTOR_MIN,
    DEMON_SPEED_FACTOR_STEP, DemonStyle, HordeStyle, WAVE_EVERY_MAX, WAVE_EVERY_MIN,
    WAVE_EVERY_STEP, WAVE_LEN_MAX, WAVE_LEN_MIN, WAVE_LEN_STEP, WAVE_SIZE_MAX, WAVE_SIZE_MIN,
    WAVE_SIZE_STEP,
};
use crate::determinism::Determinism;
use crate::human::{
    HUMAN_SPEED_SPREAD_MAX, HUMAN_SPEED_SPREAD_MIN, HUMAN_SPEED_SPREAD_STEP, HumanStyle,
};
use crate::rng::{MAX_SEED, SEED_ROLL_RANGE, WorldSeed};
use crate::telemetry::Telemetry;

/// Какой счётчик показывает строка; компонент висит на тексте значения.
#[derive(Component, Clone, Copy)]
enum StatRow {
    Pawns,
    Demons,
    Souls,
}

/// Поле ввода seed'а мира.
#[derive(Component)]
struct SeedField;

pub struct UiStatsPlugin;

impl Plugin for UiStatsPlugin {
    fn build(&self, app: &mut App) {
        // ручки панелей World, Demon и Human — их подписи и бегунки ведёт кит.
        // `HumanStyle` регистрирует ещё и панель Navigation (радиус тела);
        // повторный вызов кит отбрасывает сам
        app.add_knobs::<DemonStyle>()
            .add_knobs::<HordeStyle>()
            .add_knobs::<HumanStyle>()
            .add_knobs::<Determinism>()
            .add_systems(
                Startup,
                (render_hud_counters, build_sim_tab).in_set(UiBuildSet::Sections),
            )
            .add_systems(
                Update,
                (
                    sync_world_counts.after(crate::census::count_census),
                    // гейт ввода — условием расписания (AGENTS.md), а не
                    // ранним выходом из тела
                    apply_seed_on_enter.run_if(input_just_pressed(KeyCode::Enter)),
                    sync_seed_field.run_if(resource_changed::<WorldSeed>),
                ),
            );
    }
}

/// Строка-счётчик: подпись слева, белое число справа — та же разметка,
/// что у шапки строки-ползунка (`ui::knob::spawn_knob`).
fn count_row(label: &str, row: StatRow) -> impl Bundle {
    (
        super::ui_row(6.),
        children![
            (
                row_label(label),
                // распорка: подпись забирает всю ширину, число прижимается
                // к правому краю строки
                Node {
                    flex_grow: 1.,
                    ..default()
                },
            ),
            (row, row_value("0")),
        ],
    )
}

/// Разметка строки-тумблера: подпись слева, значение справа.
fn toggle_row_node() -> Node {
    Node {
        display: Display::Flex,
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::Center,
        column_gap: px(6.),
        padding: UiRect {
            top: px(4.),
            right: px(8.),
            bottom: px(4.),
            left: px(8.),
        },
        ..default()
    }
}

/// Подпись строки-тумблера — распорка, прижимающая значение к правому краю.
fn toggle_row_label(text: &str) -> impl Bundle {
    (
        row_label(text),
        Node {
            flex_grow: 1.,
            ..default()
        },
    )
}

/// Строка seed'а: подпись, поле ввода и кнопка перегенерации.
///
/// Ввод применяется по Enter, а не на каждое нажатие: смена seed'а
/// перезапускает мир, и перезапуск на каждой набранной цифре был бы
/// невыносим.
fn spawn_seed_row(commands: &mut Commands, seed: u64) -> Entity {
    let field = commands
        .spawn((
            SeedField,
            // в 0.20 рабочее поле ввода — это `TextInput` (наблюдатели и
            // клавиатура), а `EditableText` — только состояние текста
            TextInput,
            EditableText {
                // видимая ширина текста чуть у́же ноды — под её padding
                visible_width: Some(86.),
                allow_newlines: false,
                ..EditableText::new(seed.to_string())
            },
            TextLayout::no_wrap(),
            ThemeTextColor(tokens::TEXT_INPUT_TEXT),
            TextCursorStyle::default(),
            TabIndex(0),
            Node {
                // ширина прибита, а не `flex_grow`: растущее поле выпихивало
                // кнопку перегенерации за правый край панели
                width: px(110.),
                padding: UiRect::all(px(2.)),
                ..default()
            },
            ThemeBackgroundColor(tokens::TEXT_INPUT_BG),
        ))
        .id();

    let row = commands
        .spawn((
            super::ui_node(toggle_row_node()),
            panel_block_background(),
            children![toggle_row_label("Seed")],
        ))
        .id();
    commands.entity(row).add_child(field);

    super::spawn_panel_button(
        commands,
        row,
        (),
        "new",
        false,
        |_activate: On<Activate>, mut seed: ResMut<WorldSeed>| {
            // единственное место, где ещё нужна системная энтропия: сам
            // жребий нового мира. Диапазон девятизначный — seed должен
            // читаться с экрана и набираться руками
            seed.0 = rand::rng().random_range(0..SEED_ROLL_RANGE);
        },
    );
    row
}

/// HUD-блок счётчиков: три живых числа прогона поверх карты, **вне** вкладок.
///
/// Не в секции World вкладки Sim, хотя они и про прогон: за счётчиками смотрят
/// непрерывно, и прятать их за выбором вкладки значило бы смотреть на симуляцию
/// в щёлку. Строкой первой в колонке — под меткой BRP, над панелью настроек.
fn render_hud_counters(mut commands: Commands, panes: Res<SettingsPanes>) {
    let counters = commands
        .spawn((
            super::ui_node(Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                row_gap: px(2.),
                padding: UiRect {
                    top: px(6.),
                    right: px(8.),
                    bottom: px(6.),
                    left: px(8.),
                },
                width: percent(100),
                ..default()
            }),
            panel_background(),
            Name::new("hud_counters"),
            children![
                count_row("Pawns", StatRow::Pawns),
                count_row("Demons", StatRow::Demons),
                count_row("Souls reaped", StatRow::Souls),
            ],
        ))
        .id();
    // первым ребёнком: панель настроек оболочка положила в колонку раньше
    // (`UiBuildSet::Shell`), а счётчики стоят над ней
    commands
        .entity(panes.column())
        .insert_children(0, &[counters]);
}

fn build_sim_tab(
    mut commands: Commands,
    panes: Res<SettingsPanes>,
    style: Res<DemonStyle>,
    horde: Res<HordeStyle>,
    human_style: Res<HumanStyle>,
    determinism: Res<Determinism>,
    seed: Res<WorldSeed>,
) {
    let pane = panes.pane(SettingsTab::Sim);
    let world_panel = spawn_section(
        &mut commands,
        pane,
        SectionSlot::World,
        panel_title("World"),
        "world_sim_section",
    );

    // тумблер детерминированного режима и поле seed'а — свойства мира целиком,
    // а не вида. Расталкивание и слоты стояли здесь по той же логике, но
    // уехали в подвкладки панели Navigation: они про перемещение, и ручек у
    // них столько, что World переставал читаться как сводка прогона
    spawn_cycle_row(
        &mut commands,
        world_panel,
        "Deterministic",
        ROW_LEFT_PX,
        &*determinism,
        CycleBinding {
            // рестарт заказывает наблюдатель в `determinism.rs`: прогон
            // детерминирован или нет с тика 0, переключить его на ходу нельзя
            cycle: |mode| mode.0 = !mode.0,
            text: |mode| on_off(mode.0).to_string(),
        },
    );
    let seed_row = spawn_seed_row(&mut commands, seed.0);
    commands.entity(world_panel).add_child(seed_row);

    let panel = spawn_section(
        &mut commands,
        pane,
        SectionSlot::Demon,
        panel_title("Demon"),
        "demon_style_section",
    );

    // кап — целочисленная ручка: шаг целый, и текст без дробной части, так
    // что округление ползунка и есть само значение
    spawn_knob(
        &mut commands,
        panel,
        "Max demons",
        &*style,
        SliderBinding {
            get: |style| style.cap() as f32,
            set: |style, value| style.set_cap(value as usize),
            range: (DEMON_CAP_MIN, DEMON_CAP_MAX, DEMON_CAP_STEP),
            text: |value| format!("{value:.0}"),
        },
    );
    spawn_knob(
        &mut commands,
        panel,
        "Spawn every",
        &*style,
        SliderBinding {
            get: |style| style.interval(),
            set: |style, value| style.set_interval(value),
            range: (
                DEMON_SPAWN_INTERVAL_MIN,
                DEMON_SPAWN_INTERVAL_MAX,
                DEMON_SPAWN_INTERVAL_STEP,
            ),
            text: |value| format!("{value:.2} s"),
        },
    );
    // волны орды: размер (ноль — волн нет, фон-only), затишье между ними и
    // порция выпуска за тик. Ряды идут после спавнерных: фон и волна —
    // две половины одного пополнения
    spawn_knob(
        &mut commands,
        panel,
        "Wave size",
        &*horde,
        SliderBinding {
            get: |horde| horde.wave_size() as f32,
            set: |horde, value| horde.set_wave_size(value as usize),
            range: (WAVE_SIZE_MIN, WAVE_SIZE_MAX, WAVE_SIZE_STEP),
            text: |value| format!("{value:.0}"),
        },
    );
    spawn_knob(
        &mut commands,
        panel,
        "Wave every",
        &*horde,
        SliderBinding {
            get: |horde| horde.wave_every(),
            set: |horde, value| horde.set_wave_every(value),
            range: (WAVE_EVERY_MIN, WAVE_EVERY_MAX, WAVE_EVERY_STEP),
            text: |value| format!("{value:.0} s"),
        },
    );
    spawn_knob(
        &mut commands,
        panel,
        "Wave length",
        &*horde,
        SliderBinding {
            get: |horde| horde.wave_len() as f32,
            set: |horde, value| horde.set_wave_len(value as usize),
            range: (WAVE_LEN_MIN, WAVE_LEN_MAX, WAVE_LEN_STEP),
            text: |value| format!("{value:.0}/tick"),
        },
    );
    // скорость и бросок — проценты: множитель «1.3» на панели ничего не
    // сообщает, «130%» и «+30%» читаются сразу
    spawn_knob(
        &mut commands,
        panel,
        "Speed",
        &*style,
        SliderBinding {
            get: |style| style.speed(),
            set: |style, value| style.set_speed(value),
            range: (
                DEMON_SPEED_FACTOR_MIN,
                DEMON_SPEED_FACTOR_MAX,
                DEMON_SPEED_FACTOR_STEP,
            ),
            text: |value| format!("{:.0}%", value * 100.0),
        },
    );
    spawn_knob(
        &mut commands,
        panel,
        "Lunge boost",
        &*style,
        SliderBinding {
            get: |style| style.lunge(),
            set: |style, value| style.set_lunge(value),
            range: (
                DEMON_LUNGE_BOOST_MIN,
                DEMON_LUNGE_BOOST_MAX,
                DEMON_LUNGE_BOOST_STEP,
            ),
            text: |value| format!("+{:.0}%", value * 100.0),
        },
    );

    let human_panel = spawn_section(
        &mut commands,
        pane,
        SectionSlot::Human,
        panel_title("Human"),
        "human_style_section",
    );

    // со знаком, потому что это полуширина: «15%» читалось бы как «все на 15%
    // быстрее». Знак — ASCII `+/-`, а не «±»: встроенный шрифт (фича
    // `default_font`) — узкая подвыборка, и всё вне ASCII рисуется квадратом
    spawn_knob(
        &mut commands,
        human_panel,
        "Speed spread",
        &*human_style,
        SliderBinding {
            get: |style| style.spread(),
            set: |style, value| style.set_spread(value),
            range: (
                HUMAN_SPEED_SPREAD_MIN,
                HUMAN_SPEED_SPREAD_MAX,
                HUMAN_SPEED_SPREAD_STEP,
            ),
            text: |value| format!("+/-{:.0}%", value * 100.0),
        },
    );
}

/// Счётчики панели: живая перепись ([`Census`], считается раз в кадр — раньше
/// каждый запрос был своим) и накопительные исходы ([`Telemetry`]). После
/// переписи в том же `Update`, чтобы число на панели было снимком этого же
/// кадра.
fn sync_world_counts(
    census: Res<Census>,
    telemetry: Res<Telemetry>,
    mut labels: Query<(&StatRow, &mut Text)>,
) {
    for (row, mut text) in &mut labels {
        let value = match row {
            StatRow::Pawns => census.humans,
            StatRow::Demons => census.demons,
            StatRow::Souls => telemetry.killed,
        };
        text.set_if_neq(Text(value.to_string()));
    }
}

/// Enter в поле seed'а применяет набранное (гейт — `run_if` в расписании).
/// Дальше всё делает наблюдатель за `WorldSeed` в `determinism.rs`: он
/// заказывает рестарт.
///
/// Неразобранный ввод не молчит, а откатывается к текущему seed'у — иначе
/// опечатка выглядела бы как «поле приняло, а мир не перезапустился».
fn apply_seed_on_enter(
    focus: Res<InputFocus>,
    mut seed: ResMut<WorldSeed>,
    mut fields: Query<&mut EditableText, With<SeedField>>,
) {
    let Some(focused) = focus.get() else {
        return;
    };
    let Ok(mut field) = fields.get_mut(focused) else {
        return;
    };
    match field.value().to_string().trim().parse::<u64>() {
        // потолок — `i64`: `toml` не умеет хранить больше, и seed не пережил
        // бы перезапуск приложения
        Ok(value) if value <= MAX_SEED => {
            seed.set_if_neq(WorldSeed(value));
        }
        _ => set_field_text(&mut field, seed.0),
    }
}

/// Записать в поле текст: у `EditableText` нет сеттера значения, а
/// пересоздавать компонент нельзя — потеряется настройка ширины.
fn set_field_text(field: &mut EditableText, seed: u64) {
    field.editor_mut().set_text(&seed.to_string());
    // курсор в конец — как это делает сам `EditableText::new`
    field.queue_edit(TextEdit::TextEnd(false));
}

/// Поле вслед за ресурсом: кнопка перегенерации, BRP, восстановленные
/// настройки. Пока поле в фокусе — не трогаем: иначе синхронизация затирала
/// бы то, что человек набирает.
fn sync_seed_field(
    seed: Res<WorldSeed>,
    focus: Res<InputFocus>,
    mut fields: Query<(Entity, &mut EditableText), With<SeedField>>,
) {
    for (entity, mut field) in &mut fields {
        if focus.get() == Some(entity) {
            continue;
        }
        set_field_text(&mut field, seed.0);
    }
}
