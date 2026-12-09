//! Состояние панели инспектора точки ([`super`]) — всё, что панель знает о
//! точке под курсором, одним объектом: находки и выбор среди них, окно строк
//! списка за выбором, пины с цветами и признак «галочка подсветки включена».
//!
//! Системы панели — тонкие адаптеры. Событие становится операцией здесь:
//! курсор пришёл или ушёл ([`InspectorState::hits_at`],
//! [`InspectorState::cursor_gone`]), нажаты скобки
//! ([`InspectorState::select_next`], [`InspectorState::select_prev`]), `\` и
//! Backspace ([`InspectorState::toggle_pin`], [`InspectorState::clear_pins`]),
//! сменилась карта ([`InspectorState::map_changed`]) или галочка
//! ([`InspectorState::set_enabled`]). Рисунок начинает с вопроса: какие
//! строки списка показывать — с выбранной и хвостом
//! ([`InspectorState::rows`]), какую форму подсвечивать
//! ([`InspectorState::highlight`]), какие пины
//! ([`InspectorState::shown_pins`]). Три правила, жившие проверками по шести
//! системам, — «пин — только при галочке», «окно едет за выбором», «смена
//! карты стирает пины» — живут в операциях и проверяются без приложения.
//!
//! Операция, которой нечего менять, ничего не трогает: счётчики перемены
//! ([`InspectorState::revision`]) стоят, и система, нарисовавшая прежнее, не
//! перерисовывает. Класс cb14bcd3: повторный сброс находок в каждом кадре
//! отмечал ресурс изменённым, и строка списка возрождалась 60 раз в секунду.
//!
//! Когда пересчитывать — сравнение набора входов целиком ([`Inputs`]): всё, чем
//! рисуются список и оба слоя подсветки, одним значением. Состояние помнит
//! последний набор, находки — тот, на котором посчитаны, слой — тот, на
//! котором нарисован; набор тот же и точка не ушла — пересчёта нет. Перечней
//! «какие ресурсы проверить» по системам больше нет: вход, забытый в одном из
//! них, был пропавшей пересборкой (класс 57552628).

use bevy::prelude::*;

use crate::map::inspect::{FeatureRef, Hit, InspectViewport};
use crate::map::{RoadStyle, TreeStyle};

/// Больше строк находок панель не показывает: дальше хвост `+N more`.
pub(super) const INSPECTOR_MAX_LINES: usize = 12;

/// Состояние панели инспектора точки: находки под курсором и выбор, окно
/// списка за выбором, пины с цветами и галочка подсветки — см. док модуля.
#[derive(Resource)]
pub(super) struct InspectorState {
    /// Точка, в которой посчитаны находки, метры карты. `INFINITY` — курсора
    /// на карте нет (вне окна просмотра или над панелью); следующая точка
    /// всегда дальше шага запроса, так что список пересчитается, как только
    /// курсор вернётся.
    point: Vec2,
    /// Находки под курсором, сверху самый верхний слой.
    hits: Vec<Hit>,
    /// Выбранная находка (листают скобки): жёлтым в списке и на карте стоит
    /// она, не обязательно верхняя.
    selected: usize,
    /// Первая видимая строка списка — окно из [`INSPECTOR_MAX_LINES`] строк,
    /// едущее за выбором, чтобы выбранная всегда была в нём.
    window: usize,
    pins: Vec<PinnedHit>,
    /// Галочка подсветки — рабочий экземпляр: в состояние его переносит
    /// система панели из ресурса настроек (`InspectorHighlight`), самого
    /// ресурса состояние не знает.
    enabled: bool,
    /// Последний набор входов, о котором состояние слышало.
    inputs: Inputs,
    /// Набор входов, на котором посчитаны находки: разошёлся с `inputs` —
    /// находки устарели при неподвижном курсоре.
    hits_inputs: Inputs,
    revision: Revision,
}

impl Default for InspectorState {
    fn default() -> Self {
        Self {
            point: Vec2::INFINITY,
            inputs: Inputs {
                tree_density: TreeStyle::default().density,
                ..Inputs::default()
            },
            hits_inputs: Inputs::default(),
            hits: Vec::new(),
            selected: 0,
            window: 0,
            pins: Vec::new(),
            // галочку состояние ещё не слышало
            enabled: false,
            revision: Revision::default(),
        }
    }
}

impl InspectorState {
    /// Последний набор входов — то, на что смотрят слои: нарисовали с одним
    /// набором, а состояние уже знает другой — слой устарел.
    pub fn inputs(&self) -> Inputs {
        self.inputs
    }

    /// Мир приносит очередной набор входов. Само по себе ничего не меняет:
    /// устаревшее выясняют [`InspectorState::hits_stale`] и слои, сравнив с
    /// тем, на чём работали.
    pub fn note_inputs(&mut self, inputs: Inputs) {
        self.inputs = inputs;
    }

    /// Находки пора пересчитать: набор входов уехал с того, на котором они
    /// посчитаны (пересобрался индекс, сдвинулось окно витрины, перевёрнулись
    /// ручки), или курсор ушёл от точки дальше шага запроса.
    pub fn hits_stale(&self, point: Vec2) -> bool {
        self.hits_inputs != self.inputs || self.point.distance(point) >= super::INSPECTOR_QUERY_STEP
    }

    /// Курсор ушёл с карты — вне окна просмотра или над панелью: список
    /// пуст, точка прочерк, выбора нет.
    pub fn cursor_gone(&mut self) {
        let was_on_map = self.point.is_finite();
        self.point = Vec2::INFINITY;
        self.hits.clear();
        self.selected = 0;
        self.window = 0;
        self.revision.list += u64::from(was_on_map);
    }

    /// Находки в точке — то, что семантический индекс насчитал под курсором.
    /// Выбор падает на верхнюю находку: список сменился, прежний номер в нём
    /// ничего не значит. Те же находки при выборе на верхней — ничего не
    /// случилось: курсор сдвинулся на шаг, а под ним то же самое.
    pub fn hits_at(&mut self, point: Vec2, hits: Vec<Hit>) {
        self.point = point;
        self.hits_inputs = self.inputs;
        if self.selected == 0 && self.hits == hits {
            return;
        }
        self.hits = hits;
        self.selected = 0;
        self.window = 0;
        self.revision.list += 1;
    }

    /// `]` — выбор на следующую находку, за последней — снова верхняя.
    pub fn select_next(&mut self) {
        self.step_selection(1);
    }

    /// `[` — выбор на предыдущую находку, перед верхней — последняя.
    pub fn select_prev(&mut self) {
        self.step_selection(self.hits.len().saturating_sub(1));
    }

    /// Один шаг листания с заворотом; список из одной находки и пустой
    /// листать некуда — ничего не происходит.
    fn step_selection(&mut self, forward: usize) {
        if self.hits.is_empty() {
            return;
        }
        let selected = (self.selected + forward) % self.hits.len();
        if selected == self.selected {
            return;
        }
        self.selected = selected;
        self.window = window_following(self.window, selected);
        self.revision.list += 1;
    }

    /// `\` — запинить выбранную находку, а с запиненной пин снять: тоггл по
    /// адресу элемента ([`FeatureRef`]) — один и тот же элемент в списке и в
    /// пинах совпадает. Только при включённой галочке: пин — часть подсветки,
    /// без неё панель пины не показывает и клавиша молчит. Пока находок нет,
    /// нажатие ничего не делает.
    pub fn toggle_pin(&mut self) {
        if !self.enabled {
            return;
        }
        let Some(hit) = self.hits.get(self.selected) else {
            return;
        };
        if let Some(at) = self
            .pins
            .iter()
            .position(|pin| pin.hit.feature == hit.feature)
        {
            self.pins.remove(at);
        } else {
            let color = free_color(&self.pins);
            self.pins.push(PinnedHit {
                hit: hit.clone(),
                color,
            });
        }
        self.revision.pins += 1;
    }

    /// Backspace стирает все пины разом — сброс не про элемент, выбор не
    /// нужен. Тоже только при галочке: без неё пины не видны, и стереть
    /// невидимое — сюрприз при включении.
    pub fn clear_pins(&mut self) {
        if !self.enabled || self.pins.is_empty() {
            return;
        }
        self.pins.clear();
        self.revision.pins += 1;
    }

    /// Новая карта — чужие индексы находок: пины указывали в старую. Стирает
    /// независимо от галочки: устаревший пин неверен и скрытым.
    pub fn map_changed(&mut self) {
        if self.pins.is_empty() {
            return;
        }
        self.pins.clear();
        self.revision.pins += 1;
    }

    /// Галочка подсветки. С ней едут подсветка под курсором и показ пинов;
    /// сами пины при выключении остаются и возвращаются со следующим
    /// включением.
    pub fn set_enabled(&mut self, on: bool) {
        if self.enabled == on {
            return;
        }
        self.enabled = on;
        self.revision.enabled += 1;
    }

    /// Курсор на карте — в точке, где у панели есть что спрашивать.
    pub fn cursor_on_map(&self) -> bool {
        self.point.is_finite()
    }

    /// Строки списка находок: окно видимых, какая из них выбрана и сколько
    /// находок осталось за окном.
    pub fn rows(&self) -> Rows<'_> {
        debug_assert!(
            self.hits.is_empty()
                || (self.window..self.window + INSPECTOR_MAX_LINES).contains(&self.selected),
            "выбранная находка вне окна списка",
        );
        let end = (self.window + INSPECTOR_MAX_LINES).min(self.hits.len());
        Rows {
            hits: &self.hits[self.window..end],
            selected: self.selected.saturating_sub(self.window),
            more: self.hits.len() - end,
        }
    }

    /// Что рисует слой подсветки под курсором: `None` — галочка снята или
    /// ничего не выбрано; у запиненной выбранной — цвет её пина (штриховка
    /// «жёлтый + цвет пина» вместо жёлтой заливки).
    pub fn highlight(&self) -> Option<Highlight> {
        if !self.enabled {
            return None;
        }
        let hit = self.hits.get(self.selected)?;
        let pin = self
            .pins
            .iter()
            .find(|pin| pin.hit.feature == hit.feature)
            .map(|pin| pin.color);
        Some(Highlight {
            feature: hit.feature,
            pin,
        })
    }

    /// Все пины — как они стоят, независимо от галочки.
    pub fn pins(&self) -> &[PinnedHit] {
        &self.pins
    }

    /// Пины, которые показывают: `None` — галочка снята, слой и блок пинов
    /// спрятаны.
    pub fn shown_pins(&self) -> Option<&[PinnedHit]> {
        self.enabled.then_some(self.pins.as_slice())
    }

    /// Счётчик части показа: растёт, когда меняется хоть что-то из того, что
    /// в неё входит (сумма счётчиков этих данных — каждый только растёт, так
    /// что сумма стоит на месте ровно тогда, когда стоят все). Система
    /// сравнивает его с тем, что нарисовала: равен — рисунок в силе.
    pub fn revision(&self, part: Part) -> u64 {
        let Revision {
            list,
            pins,
            enabled,
        } = self.revision;
        match part {
            Part::List => list,
            Part::Pins => pins,
            Part::ShownPins => pins + enabled,
        }
    }
}

/// Часть показа — то, что одна система панели рисует. Система помнит счётчик
/// части с прошлого рисунка ([`InspectorState::revision`]) и перерисовывает,
/// только когда он ушёл. Слою подсветки под курсором счётчик не нужен: его
/// вид — [`Highlight`] — мал и сравнивается с нарисованным целиком.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// Строки списка находок: находки, выбор и окно за ним.
    List,
    /// Строки пинов: набор пинов — панель перечисляет их и при снятой галочке,
    /// блок прячет другая система.
    Pins,
    /// Слой пинов и видимость их блока: набор пинов и галочка.
    ShownPins,
}

/// Счётчики перемены — по одному на родник данных состояния. Операция
/// поднимает счётчики того, что написала, и только когда написала иначе.
#[derive(Default)]
struct Revision {
    list: u64,
    pins: u64,
    enabled: u64,
}

/// Что показывает список находок: видимые строки — окно списка, — какая из
/// них выбрана и сколько находок осталось за окном (хвост `+N more`). Строк
/// нет — под курсором ничего не нарисовано (или карты нет); панель печатает
/// прочерк.
#[derive(Debug, PartialEq)]
pub(super) struct Rows<'a> {
    /// Видимые строки, сверху вниз.
    pub hits: &'a [Hit],
    /// Номер выбранной внутри `hits`.
    pub selected: usize,
    /// Находок за окном — хвост `+N more`.
    pub more: usize,
}

/// Набор входов панели — всё, чем рисуются находки и оба слоя подсветки:
/// каким индексом отвечает карта, где он лежит и какое окно вырезает, с каким
/// стилем дорог и с какой плотностью деревьев отвечают находки. Одно значение:
/// читатели сравнивают его с тем, на котором работали, целиком.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Inputs {
    /// Какое поколение семантического индекса отвечает: индекс — не значение
    /// (его не сравнить), адаптер считает его пересборки. Сам индекс в набор
    /// не входит — он общий у карты, панель только спрашивает.
    pub index: u64,
    /// Сдвиг карты витрины ([`crate::map::inspect::InspectOrigin`]): слой
    /// стоит в мире на «карта + сдвиг».
    pub origin: Vec2,
    /// Окно просмотра курсора ([`InspectViewport`]): витрина режет им и
    /// находки, и слой.
    pub viewport: InspectViewport,
    /// Стиль дорог: от него зависят и ответ индекса (полосы тротуаров), и
    /// форма находки.
    pub roads: RoadStyle,
    /// Плотность деревьев (`TreeStyle::density`) — единственное, что индекс
    /// читает у набора деревьев: ранг дерева в наборе и есть порог его
    /// появления. Форма дерева от неё не зависит.
    pub tree_density: f32,
}

/// Что рисует слой подсветки под курсором: форма выбранной находки и — если
/// она запинена — цвет её пина.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Highlight {
    pub feature: FeatureRef,
    /// Цвет пина, которым штриховать; `None` — жёлтая заливка.
    pub pin: Option<usize>,
}

/// Окно вслед за выбором — минимальным сдвигом: пока выбранная внутри окна,
/// окно стоит; выбор ушёл за нижний край — выбранная становится последней
/// строкой, за верхний — первой.
fn window_following(window: usize, selected: usize) -> usize {
    if selected < window {
        selected
    } else if selected >= window + INSPECTOR_MAX_LINES {
        selected + 1 - INSPECTOR_MAX_LINES
    } else {
        window
    }
}

/// Запиненная находка: находка и её цвет. Цвет закрепляется за пином на всю
/// его жизнь — снятие другого пина перекраски не трогает (см. [`free_color`]).
#[derive(Debug)]
pub(super) struct PinnedHit {
    pub hit: Hit,
    pub color: usize,
}

/// Палитра пинов: каждый запиненный элемент красится своим цветом — слой
/// на карте и фон его строки в панели одним цветом, — чтобы по скриншоту было
/// видно, какой подсвеченный элемент какой строке принадлежит. Цвет
/// закрепляется за пином на всю его жизнь: снятие пина не перекрашивает
/// остальные, а освободившийся цвет достаётся следующему пину
/// ([`free_color`]). Жёлтого в палитре нет: он у подсветки под курсором.
/// Пинов больше палитры — цвета замыкаются по модулю, два пина могут
/// совпасть.
const PIN_COLORS: [Color; 6] = [
    Color::srgba(1.0, 0.5, 0.0, 0.3),    // orange
    Color::srgba(0.15, 0.85, 0.15, 0.3), // green
    Color::srgba(0.1, 0.9, 1.0, 0.3),    // cyan
    Color::srgba(0.25, 0.45, 1.0, 0.3),  // blue
    Color::srgba(1.0, 0.15, 0.9, 0.3),   // magenta
    Color::srgba(1.0, 0.12, 0.12, 0.3),  // red
];

/// Цвет пина по его закреплённому индексу.
pub(super) fn pinned_color(color_index: usize) -> Color {
    PIN_COLORS[color_index % PIN_COLORS.len()]
}

/// Наименьший свободный цвет: снятый пин отдаёт свой цвет следующему,
/// живые пины цветов не меняют.
fn free_color(pinned: &[PinnedHit]) -> usize {
    let mut color = 0;
    while pinned.iter().any(|pin| pin.color == color) {
        color += 1;
    }
    color
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::inspect::HitSource;

    const POINT: Vec2 = Vec2::new(100., 100.);

    fn hit(at: usize) -> Hit {
        Hit {
            z: 0.0,
            label: format!("hit {at}"),
            src: HitSource::Osm,
            id: None,
            feature: FeatureRef::Tree(at as u32),
        }
    }

    /// Находки `from..from + n` под курсором: панель только что спросила
    /// индекс.
    fn under_cursor(state: &mut InspectorState, from: usize, n: usize) {
        let hits = (from..from + n).map(hit).collect();
        state.hits_at(POINT, hits);
    }

    fn selected(state: &InspectorState) -> usize {
        let rows = state.rows();
        match rows.hits[rows.selected].feature {
            FeatureRef::Tree(at) => at as usize,
            other => panic!("not a tree: {other:?}"),
        }
    }

    /// Первая видимая строка списка — где стоит окно.
    fn first_visible(state: &InspectorState) -> usize {
        match state.rows().hits[0].feature {
            FeatureRef::Tree(at) => at as usize,
            other => panic!("not a tree: {other:?}"),
        }
    }

    fn colors_of(state: &InspectorState) -> Vec<usize> {
        state.pins().iter().map(|pin| pin.color).collect()
    }

    /// Сколько пинов показывается: `None` — галочка снята.
    fn shown_len(state: &InspectorState) -> Option<usize> {
        state.shown_pins().map(<[PinnedHit]>::len)
    }

    const PARTS: [Part; 3] = [Part::List, Part::Pins, Part::ShownPins];

    fn revisions(state: &InspectorState) -> [u64; 3] {
        PARTS.map(|part| state.revision(part))
    }

    /// Список показывает окно из [`INSPECTOR_MAX_LINES`] строк, остальное
    /// считает хвостом `+N more`.
    #[test]
    fn the_list_shows_a_window_and_counts_the_rest_as_its_tail() {
        let mut state = InspectorState::default();
        // курсора на карте нет — ни строк, ни хвоста (панель печатает прочерк)
        assert!(state.rows().hits.is_empty());
        assert_eq!(state.rows().more, 0);

        under_cursor(&mut state, 0, 20);
        let rows = state.rows();
        assert_eq!(rows.hits.len(), INSPECTOR_MAX_LINES);
        assert_eq!(rows.more, 20 - INSPECTOR_MAX_LINES);
        assert_eq!(rows.selected, 0);

        // список короче окна — хвоста нет
        under_cursor(&mut state, 0, 5);
        let rows = state.rows();
        assert_eq!(rows.hits.len(), 5);
        assert_eq!(rows.more, 0);
        // ровно окно — хвоста тоже нет
        under_cursor(&mut state, 0, INSPECTOR_MAX_LINES);
        assert_eq!(state.rows().more, 0);
    }

    /// Выбранная строка всегда в окне, на какой бы глубине ни стоял выбор:
    /// окно едет за ним минимальным сдвигом. Класс cb14bcd3 — выбор уходил за
    /// хвост: подсветка на карте была, строки под ней не было.
    #[test]
    fn the_selected_row_stays_in_the_window_at_any_depth() {
        let mut state = InspectorState::default();
        state.set_enabled(true);
        under_cursor(&mut state, 0, 20);
        // (выбранная, первая видимая): окно стоит на голове списка, пока
        // выбор внутри него; за нижним краем едет строка за шагом, так что
        // выбранная — последняя строка; назад едет, только когда выбор уходит
        // за голову окна
        let walked = [
            (0, 0),
            (11, 0),
            (12, 1),
            (15, 4),
            (19, 8),
            (12, 8),
            (11, 8),
            (7, 7),
            (3, 3),
            (0, 0),
        ];
        let mut at = 0;
        for (want, first) in walked {
            while at < want {
                state.select_next();
                at += 1;
            }
            while at > want {
                state.select_prev();
                at -= 1;
            }
            let rows = state.rows();
            assert_eq!(selected(&state), want);
            assert_eq!(first_visible(&state), first, "selected {want}");
            assert_eq!(
                rows.hits[rows.selected].feature,
                FeatureRef::Tree(want as u32)
            );
            assert_eq!(
                state.highlight().map(|highlight| highlight.feature),
                Some(FeatureRef::Tree(want as u32))
            );
        }
    }

    /// Листание заворачивает с обоих концов: за последней находкой — верхняя,
    /// перед верхней — последняя.
    #[test]
    fn cycling_wraps_at_both_ends() {
        let mut state = InspectorState::default();
        under_cursor(&mut state, 0, 20);
        state.select_prev();
        assert_eq!(selected(&state), 19);
        assert_eq!(first_visible(&state), 8);
        state.select_next();
        assert_eq!(selected(&state), 0);
        assert_eq!(first_visible(&state), 0);
    }

    /// Пересчёт находок сбрасывает выбор на верхнюю — список сменился.
    #[test]
    fn a_recompute_resets_the_selection_to_the_top_hit() {
        let mut state = InspectorState::default();
        under_cursor(&mut state, 0, 20);
        state.select_next();
        state.select_next();
        assert_eq!(selected(&state), 2);
        // курсор сдвинулся на шаг — под ним другие находки
        under_cursor(&mut state, 20, 20);
        let rows = state.rows();
        assert_eq!(selected(&state), 20);
        assert_eq!(first_visible(&state), 20);
        assert_eq!(rows.more, 8);
    }

    /// Курсор ушёл с карты — список пуст и подсветки нет; повторный уход
    /// ничего не двигает.
    #[test]
    fn the_cursor_leaving_clears_the_list() {
        let mut state = InspectorState::default();
        state.set_enabled(true);
        under_cursor(&mut state, 0, 5);
        assert!(state.cursor_on_map());
        assert!(state.highlight().is_some());

        state.cursor_gone();
        assert!(!state.cursor_on_map());
        assert!(state.rows().hits.is_empty());
        assert_eq!(state.highlight(), None);

        // список пересчитывается, как только курсор вернулся
        under_cursor(&mut state, 0, 5);
        assert_eq!(state.rows().hits.len(), 5);
    }

    /// Наведённый запиненный элемент подсвечивается с цветом своего пина;
    /// снятие пина возвращает жёлтую заливку.
    #[test]
    fn a_pinned_hit_under_the_cursor_hatches_in_its_pin_color() {
        let mut state = InspectorState::default();
        state.set_enabled(true);
        under_cursor(&mut state, 0, 3);
        assert_eq!(
            state.highlight(),
            Some(Highlight {
                feature: FeatureRef::Tree(0),
                pin: None
            })
        );

        state.toggle_pin();
        assert_eq!(
            state.highlight().map(|highlight| highlight.pin),
            Some(Some(0))
        );

        // выбор ушёл с запиненного — его подсветка без цвета пина
        state.select_next();
        assert_eq!(
            state.highlight(),
            Some(Highlight {
                feature: FeatureRef::Tree(1),
                pin: None
            })
        );
        state.select_prev();
        assert_eq!(
            state.highlight().map(|highlight| highlight.pin),
            Some(Some(0))
        );

        // `\` на том же выборе снимает пин — снова жёлтая заливка
        state.toggle_pin();
        assert_eq!(state.highlight().map(|highlight| highlight.pin), Some(None));
    }

    /// Пин — часть подсветки: при снятой галочке `\` и Backspace молчат, слой
    /// и блок пинов спрятаны, а поставленные пины переживают выключение.
    #[test]
    fn pins_are_gated_by_the_checkbox_and_survive_it() {
        let mut state = InspectorState::default();
        under_cursor(&mut state, 0, 3);
        // галочка снята: `\` не пинит, подсветки нет
        state.toggle_pin();
        assert!(state.pins().is_empty());
        assert_eq!(state.highlight(), None);
        assert!(state.shown_pins().is_none());

        state.set_enabled(true);
        assert!(state.highlight().is_some());
        state.toggle_pin();
        assert_eq!(shown_len(&state), Some(1));

        // сняли галочку: пин остался, но не показывается, и Backspace его не трогает
        state.set_enabled(false);
        assert_eq!(state.pins().len(), 1);
        assert!(state.shown_pins().is_none());
        assert_eq!(state.highlight(), None);
        state.clear_pins();
        assert_eq!(state.pins().len(), 1);

        // вернули галочку — пин на месте, Backspace стирает
        state.set_enabled(true);
        assert_eq!(shown_len(&state), Some(1));
        state.clear_pins();
        assert!(state.pins().is_empty());
    }

    /// Цвет закрепляется за пином на всю его жизнь: снятие другого пина
    /// выживших не перекрашивает, освободившийся цвет достаётся следующему.
    #[test]
    fn a_freed_color_goes_to_the_next_pin_and_survivors_keep_theirs() {
        let mut state = InspectorState::default();
        state.set_enabled(true);
        let pin = |state: &mut InspectorState, at: usize| {
            state.hits_at(POINT, vec![hit(at)]);
            state.toggle_pin();
        };
        // цвета по порядку постановки: 0, 1, 2 — следующий пин берёт 3
        for at in 0..4 {
            pin(&mut state, at);
        }
        assert_eq!(colors_of(&state), [0, 1, 2, 3]);
        // сняли пин с цветом 1 — следующий берёт именно его, а цвета
        // выживших (0, 2, 3) не трогаются
        pin(&mut state, 1);
        assert_eq!(colors_of(&state), [0, 2, 3]);
        pin(&mut state, 9);
        assert_eq!(colors_of(&state), [0, 2, 3, 1]);
        // вся палитра занята — цвет уходит за её пределы и замыкается по модулю
        for at in 10..12 {
            pin(&mut state, at);
        }
        assert_eq!(colors_of(&state), [0, 2, 3, 1, 4, 5]);
        pin(&mut state, 12);
        assert_eq!(colors_of(&state), [0, 2, 3, 1, 4, 5, 6]);
        assert_eq!(pinned_color(6), PIN_COLORS[0]);
    }

    /// Смена карты стирает пины: их находки указывали в старую. Без пинов
    /// смена ничего не двигает.
    #[test]
    fn a_map_change_erases_the_pins() {
        let mut state = InspectorState::default();
        state.set_enabled(true);
        under_cursor(&mut state, 0, 1);
        state.toggle_pin();
        assert_eq!(shown_len(&state), Some(1));

        state.map_changed();
        assert!(state.pins().is_empty());
        assert_eq!(state.highlight().map(|highlight| highlight.pin), Some(None));

        // пинов не было — и счётчики стоят
        let before = revisions(&state);
        state.map_changed();
        assert_eq!(revisions(&state), before);
    }

    /// Ничего не изменилось — ничего не выдано: событие, которого состояние
    /// не заметило, не заставляет панель перерисовывать. Случай — расстановка
    /// и операция, которая в ней ничего не меняет; стоят все четыре счётчика.
    #[test]
    fn nothing_changed_nothing_issued() {
        let idle: [(&str, fn(&mut InspectorState), fn(&mut InspectorState)); 10] = [
            (
                "курсор уже ушёл",
                |state| state.cursor_gone(),
                |state| state.cursor_gone(),
            ),
            (
                "галочка в то же значение",
                |state| state.set_enabled(true),
                |state| state.set_enabled(true),
            ),
            (
                "скобки по пустому списку",
                |_| {},
                |state| {
                    state.select_next();
                    state.select_prev();
                },
            ),
            (
                "скобки по одной находке",
                |state| under_cursor(state, 0, 1),
                |state| {
                    state.select_next();
                    state.select_prev();
                },
            ),
            (
                "те же находки при выборе на верхней",
                |state| under_cursor(state, 0, 5),
                |state| state.hits_at(POINT + Vec2::new(0.5, 0.), (0..5).map(hit).collect()),
            ),
            (
                "`\\` при снятой галочке",
                |state| under_cursor(state, 0, 3),
                |state| state.toggle_pin(),
            ),
            (
                "`\\` без находок",
                |state| state.set_enabled(true),
                |state| state.toggle_pin(),
            ),
            (
                "Backspace без пинов",
                |state| state.set_enabled(true),
                |state| state.clear_pins(),
            ),
            (
                "Backspace при снятой галочке",
                pinned_then_disabled,
                |state| state.clear_pins(),
            ),
            (
                "смена карты без пинов",
                |state| state.set_enabled(true),
                |state| state.map_changed(),
            ),
        ];
        for (name, arrange, operation) in idle {
            let mut state = InspectorState::default();
            arrange(&mut state);
            let before = revisions(&state);
            operation(&mut state);
            assert_eq!(revisions(&state), before, "{name}");
        }
    }

    /// Счётчик части показа уходит всякий раз, когда меняется сам вид этой
    /// части — иначе система стояла бы на устаревшем рисунке. Таблица:
    /// операция × расстановка. Обратное верно не всегда, и это не беда: пины,
    /// изменившиеся под снятой галочкой, двигают счётчик показа пинов, хотя
    /// их вид (спрятаны) тот же — система выводит прежнюю видимость и ничего
    /// не пишет. Операция, не изменившая ничего, счётчиков не трогает —
    /// проверяет `nothing_changed_nothing_issued`.
    #[test]
    fn a_revision_moves_whenever_its_view_does() {
        let operations: [(&str, fn(&mut InspectorState)); 10] = [
            ("новые находки", |state| {
                under_cursor(state, 20, 20)
            }),
            ("те же находки", |state| {
                under_cursor(state, 0, 20)
            }),
            ("курсор ушёл", |state| state.cursor_gone()),
            ("`]", |state| state.select_next()),
            ("`[`", |state| state.select_prev()),
            ("`\\`", |state| state.toggle_pin()),
            ("Backspace", |state| state.clear_pins()),
            ("смена карты", |state| state.map_changed()),
            ("галочку сняли", |state| {
                state.set_enabled(false)
            }),
            ("галочку вернули", |state| {
                state.set_enabled(true)
            }),
        ];
        let arrangements: [(&str, fn(&mut InspectorState)); 4] = [
            ("пусто, галочка снята", |_| {}),
            ("20 находок, галочка стоит", |state| {
                state.set_enabled(true);
                under_cursor(state, 0, 20);
            }),
            (
                "выбор на пятой, первая запинена",
                |state| {
                    state.set_enabled(true);
                    under_cursor(state, 0, 20);
                    state.toggle_pin();
                    for _ in 0..5 {
                        state.select_next();
                    }
                },
            ),
            ("запинена, галочка снята", pinned_then_disabled),
        ];
        for (arrangement, arrange) in arrangements {
            for (operation, operate) in operations {
                let mut state = InspectorState::default();
                arrange(&mut state);
                let before = Views::of(&state);
                let revisions_before = revisions(&state);
                operate(&mut state);
                let after = Views::of(&state);
                let moved: [bool; 3] = PARTS
                    .iter()
                    .zip(revisions_before)
                    .map(|(part, before)| state.revision(*part) != before)
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap();
                let changed = [
                    before.list != after.list,
                    before.pins != after.pins,
                    before.shown != after.shown,
                ];
                for ((part, changed), moved) in PARTS.iter().zip(changed).zip(moved) {
                    assert!(
                        !changed || moved,
                        "{arrangement} × {operation}: вид {part:?} изменился, а счётчик стоит"
                    );
                }
            }
        }
    }

    /// Три вида — как их читают системы: строки списка (подпись и
    /// выбранность), пины и показанные пины.
    #[derive(Debug, PartialEq)]
    struct Views {
        list: Vec<(String, bool)>,
        pins: Vec<(FeatureRef, usize)>,
        shown: Option<Vec<(FeatureRef, usize)>>,
    }

    impl Views {
        fn of(state: &InspectorState) -> Self {
            let rows = state.rows();
            Self {
                list: rows
                    .hits
                    .iter()
                    .enumerate()
                    .map(|(ordinal, hit)| (format!("{hit:?}"), ordinal == rows.selected))
                    .collect(),
                pins: state
                    .pins()
                    .iter()
                    .map(|pin| (pin.hit.feature, pin.color))
                    .collect(),
                shown: state.shown_pins().map(|pins| {
                    pins.iter()
                        .map(|pin| (pin.hit.feature, pin.color))
                        .collect()
                }),
            }
        }
    }

    /// Поставленный пин и снятая галочка.
    fn pinned_then_disabled(state: &mut InspectorState) {
        state.set_enabled(true);
        under_cursor(state, 0, 20);
        state.toggle_pin();
        state.set_enabled(false);
    }

    /// Поля набора входов — по имени: таблица «любой вход изменился» перебирает
    /// этот список, а помощник ниже отказывается знать поле, которого в нём нет.
    const INPUT_FIELDS: [&str; 5] = ["index", "origin", "viewport", "roads", "tree_density"];

    /// Тот же набор, с одним изменённым полем.
    fn tweaked(inputs: Inputs, field: &str) -> Inputs {
        let mut next = inputs;
        match field {
            "index" => next.index += 1,
            "origin" => next.origin = Vec2::new(300., 0.),
            "viewport" => {
                next.viewport = InspectViewport::Inside(Rect::from_corners(
                    Vec2::new(-10., -10.),
                    Vec2::new(10., 10.),
                ))
            }
            "roads" => next.roads.sidewalks = !next.roads.sidewalks,
            "tree_density" => next.tree_density += 0.25,
            other => panic!("no row for input `{other}`"),
        }
        assert_ne!(next, inputs, "row `{field}` changes nothing");
        next
    }

    /// Класс 57552628: любой вход изменился — пересчёт. Каждое поле набора
    /// само по себе делает находки устаревшими (перечень «что проверить» жил в
    /// трёх системах, и вход, забытый в одной из них, был пропавшей пересборкой
    /// слоя), а нарисовавшее с прежним набором видит в состоянии другой.
    #[test]
    fn any_changed_input_makes_the_hits_stale() {
        for field in INPUT_FIELDS {
            let mut state = InspectorState::default();
            let inputs = state.inputs();
            under_cursor(&mut state, 0, 3);
            assert!(!state.hits_stale(POINT), "{field}: fresh at the start");

            state.note_inputs(tweaked(inputs, field));
            assert!(state.hits_stale(POINT), "{field}: hits must go stale");
            assert_ne!(
                state.inputs(),
                inputs,
                "{field}: a layer drawn on the old set must redraw"
            );

            under_cursor(&mut state, 0, 3);
            assert!(!state.hits_stale(POINT), "{field}: fresh after a recount");
        }
    }

    /// Тот же набор входов — пересчёта нет, пока курсор не ушёл от точки на
    /// шаг запроса: сообщение о том же наборе ничего не устаревляет, а сдвиг
    /// меньше шага оставляет находки в силе.
    #[test]
    fn the_same_inputs_leave_the_hits_fresh_until_the_cursor_steps_away() {
        let mut state = InspectorState::default();
        state.note_inputs(state.inputs());
        // курсора не было — первая точка всегда пересчёт
        assert!(state.hits_stale(POINT));
        under_cursor(&mut state, 0, 3);

        let half = Vec2::splat(super::super::INSPECTOR_QUERY_STEP * 0.5);
        state.note_inputs(state.inputs());
        assert!(!state.hits_stale(POINT));
        assert!(!state.hits_stale(POINT + half));
        assert!(state.hits_stale(POINT + half + half));

        // набор уехал, пока курсора не было, — на возврат пересчёт и так есть
        let inputs = state.inputs();
        state.cursor_gone();
        state.note_inputs(tweaked(inputs, "index"));
        assert!(state.hits_stale(POINT));
    }
}
