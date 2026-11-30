//! **Сырой OSM** глазами игры: ручка (`RawOsmKnobs`) и перечень достроек
//! отрисовки, которые снимает её второй уровень.
//!
//! Сам уровень — значение разбора ([`RawOsm`], `parse`), оно уезжает в крейт
//! разбора вместе с разбором. Роль ресурса настроек чужому типу не приписать,
//! поэтому ручка здесь — двойник с `From` в одну сторону, из ручки в разбор.
//! Перечень достроек — тоже здесь: разбор знает только уровень, а что игра
//! рисует сверх данных, знают ветки отрисовки.

use bevy::prelude::*;
use bevy::settings::{ReflectSettingsGroup, SettingsGroup};

use crate::map::osm::parse::RawOsm;

/// **Сырой OSM** — карта без наших достроек и правок данных, чтобы на кривом
/// месте ответить «виноваты данные или наш разбор» за одно нажатие (строка
/// `Raw OSM` секции World build вкладки Debug; витрина — `ROADS_RAW=parse|draw`).
///
/// Ручка — [`RawOsm`] с ролями ресурса настроек: панель листает её, настройки
/// помнят её между запусками, а поток загрузки превращает её в уровень
/// разбора. Переключение меняет вход разбора, поэтому перезагружает мир, как
/// навтайл (`city::parse_knobs_diverged`). Что каждый уровень снимает в
/// разборе — у [`RawOsm`]; что он снимает в отрисовке — [`DrawBuildout`].
#[derive(Resource, Reflect, SettingsGroup, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "debug", key = "raw_osm")]
pub enum RawOsmKnobs {
    #[default]
    Off,
    Parse,
    Draw,
}

impl RawOsmKnobs {
    /// Следующий уровень по кругу: `Off` → `parse` → `parse+draw` → `Off`.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Parse,
            Self::Parse => Self::Draw,
            Self::Draw => Self::Off,
        }
    }

    /// Подпись строки панели — та же, что печатает отчёт разбора
    /// ([`RawOsm::label`]).
    pub fn label(self) -> &'static str {
        RawOsm::from(self).label()
    }

    /// Уровень по слову (`off`, `parse`, `draw`) — для переменной окружения
    /// витрины.
    pub fn from_word(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "" => Some(Self::Off),
            "parse" | "1" => Some(Self::Parse),
            "draw" | "2" => Some(Self::Draw),
            _ => None,
        }
    }
}

impl From<RawOsmKnobs> for RawOsm {
    fn from(value: RawOsmKnobs) -> Self {
        match value {
            RawOsmKnobs::Off => Self::Off,
            RawOsmKnobs::Parse => Self::Parse,
            RawOsmKnobs::Draw => Self::Draw,
        }
    }
}

/// Достройка отрисовки — то, что игра рисует сверх данных, чего в данных нет.
/// Перечень здесь — целостность второго уровня сырого OSM: [`RawOsm::Draw`]
/// снимает весь набор ([`Self::ALL`]), и потребитель называет свою достройку
/// в вопросе ([`disables`]), а не держит личную ветку «мы — наша достройка».
/// Новый член набора — вариант здесь, строка в [`Self::ALL`] и правка его
/// потребителя на этот вопрос; перечисленные в доке [`RawOsm::Parse`] проходы
/// — другой набор, свой у `finish_parse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawBuildout {
    /// Полная сборка дорог — склейка узлов, пары половин, разделительные,
    /// устья, газоны обочин и разметка; на сыром OSM простая лента по оси
    /// OSM (`roads::mesh_raw_roads`).
    DecoratedRoads,
    /// Разметка мест стоянок и разметка полей площадок; сама раскладка мест
    /// при этом не считается (`spawn::mesh_surfaces`).
    LotMarkings,
    /// Ряды припаркованных машин.
    ParkedCars,
    /// Стоящие вагоны.
    StandingWagons,
    /// Посаженные деревья — лес и аллеи; остаются деревья-ноды OSM.
    PlantedTrees,
}

impl DrawBuildout {
    /// Весь набор достроек отрисовки — то, что снимает [`RawOsm::Draw`].
    pub const ALL: &'static [Self] = &[
        Self::DecoratedRoads,
        Self::LotMarkings,
        Self::ParkedCars,
        Self::StandingWagons,
        Self::PlantedTrees,
    ];
}

/// Выключена ли достройка отрисовки `what` на уровне `raw`. Второй уровень
/// снимает весь набор ([`DrawBuildout::ALL`]): ответ «какие достройки
/// выключены» держит этот модуль, а не потребитель — ветка называет свою
/// достройку, и новый член набора попадает под прицел сам, коль скоро её
/// потребитель спрашивает здесь.
///
/// Свободная функция, а не метод уровня: [`RawOsm`] — значение крейта разбора,
/// и метод, приписанный чужому типу из другого модуля, держится только пока
/// они в одном крейте.
pub fn disables(raw: RawOsm, what: DrawBuildout) -> bool {
    raw == RawOsm::Draw && DrawBuildout::ALL.contains(&what)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Набор достроек отрисовки полон и снят целиком вторым уровнем: каждый
    /// член [`DrawBuildout::ALL`] отвечает «выключена» на [`RawOsm::Draw`] и
    /// «включена» ниже его. Целостность сырого OSM — вопрос этого перечня, а
    /// не дисциплина веток потребителей.
    #[test]
    fn the_draw_buildout_set_is_complete_and_draw_disables_it_whole() {
        let every = [
            DrawBuildout::DecoratedRoads,
            DrawBuildout::LotMarkings,
            DrawBuildout::ParkedCars,
            DrawBuildout::StandingWagons,
            DrawBuildout::PlantedTrees,
        ];
        for what in every {
            assert!(
                DrawBuildout::ALL.contains(&what),
                "{what:?} не попал в перечень набора"
            );
            assert!(disables(RawOsm::Draw, what), "{what:?} снят вторым уровнем");
            assert!(!disables(RawOsm::Off, what));
            assert!(!disables(RawOsm::Parse, what));
        }
    }

    /// Ручка проходит ровно уровни разбора, по возрастанию, и каждое слово
    /// переменной витрины называет свой уровень.
    #[test]
    fn the_knob_walks_the_levels_of_the_parse() {
        let off = RawOsmKnobs::default();
        let walked = [off, off.next(), off.next().next()];
        assert_eq!(
            walked.map(RawOsm::from),
            [RawOsm::Off, RawOsm::Parse, RawOsm::Draw]
        );
        assert_eq!(walked[2].next(), off);
        let words = ["off", "parse", "draw"];
        assert_eq!(words.map(RawOsmKnobs::from_word), walked.map(Some));
    }
}
