//! Посаженные деревья города: источники и собранный из них набор [`TreeSet`] —
//! то, что читают кроны, тени, поле хвои и инспектор.
//!
//! Живёт рядом с картой ([`WorldMap`](crate::map::WorldMap)), а не в
//! `MapData`: набор пересобирается на лету по ручкам панелей (раскладка
//! аллей, тумблеры источников), и в потоке загрузки его нельзя писать в карту
//! — все дорожки читают `MapData` одновременно. В снапшоте набору тоже не
//! место: он весь выводится из источников, и загрузка собирает его сама.
//!
//! Набор всегда собран и всегда отвечает своему [`PlantedTrees::composed_for`]
//! — состояния «ещё не собрано» нет. Источники расставляет посадка
//! ([`super::planting`]) — своя полоса потока загрузки, её платит каждая
//! загрузка; набор собирается из них под состав по снимку ручек.

use bevy::math::Vec2;

use super::planting::Planted;

/// Посаженное дерево: центр, радиус кроны и плотность, на которой оно
/// появляется — дерево видно, пока ползунок плотности не ниже его порога.
pub type PlantedTree = (Vec2, f32, f32);

/// Что делать с деревом аллеи, попавшим на занятое место.
///
/// Значение модели ручки `TreeRowPlacementKnobs` панели Tree rows (`trees.rs`
/// соединяет их `From`). Игра переключает его на лету, поэтому обе раскладки
/// считаются на загрузке разом (см. `planting::plant_rows`): это состояние
/// мира, а не только аргумент посадки.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TreeRowPlacement {
    /// Позиция из OSM как есть: выбрасываются только деревья в домах и в воде.
    ///
    /// Именно так, потому что ширина дороги у нас **синтезирована**
    /// по классу highway (8–16 м) и о настоящих кромках ничего не знает.
    /// Аллея вдоль бульвара сплошь и рядом лежит внутри этой ширины, и полная
    /// проверка `blocked` стёрла бы ровно те ряды, ради которых всё и делалось.
    #[default]
    Keep,
    /// Занятое место — сдвиг вперёд по ряду до свободного; не нашлось на длине
    /// одного шага — дерева нет. Дороги и газоны при этом уважаются полностью.
    Slide,
}

/// Что решает, **где именно** встанут деревья аллеи: политика размещения и то,
/// слушаем ли мы шаг из тегов OSM. Обе оси меняют позиции, а не вид, поэтому
/// каждое сочетание раскладывается на загрузке и переключение в UI остаётся
/// пересборкой массива, а не пересадкой (см. [`RowTrees`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeRowLayout {
    pub placement: TreeRowPlacement,
    /// `true` — шаг берётся из `spacing` / `count`, и ползунок плотности такой
    /// ряд не прореживает. `false` — теги игнорируются, ряд живёт по ползунку
    /// наравне с лесом.
    pub osm_spacing: bool,
}

impl Default for TreeRowLayout {
    fn default() -> Self {
        // по умолчанию данные важнее ползунка: если картограф проставил шаг,
        // он знает про эту аллею больше, чем наша формула
        Self {
            placement: TreeRowPlacement::default(),
            osm_spacing: true,
        }
    }
}

impl TreeRowLayout {
    pub const ALL: [Self; 4] = [
        Self {
            placement: TreeRowPlacement::Keep,
            osm_spacing: true,
        },
        Self {
            placement: TreeRowPlacement::Keep,
            osm_spacing: false,
        },
        Self {
            placement: TreeRowPlacement::Slide,
            osm_spacing: true,
        },
        Self {
            placement: TreeRowPlacement::Slide,
            osm_spacing: false,
        },
    ];
}

/// Аллеи, разложенные под каждое сочетание [`TreeRowLayout`]. Четыре варианта
/// вместо одного стоят копейки — рядов на карте сотни против десятков тысяч
/// лесных деревьев, — а взамен переключение любой из двух ручек не трогает
/// индексы близости, которые строятся по всем домам и дорогам карты.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowTrees([Vec<PlantedTree>; 4]);

impl RowTrees {
    fn slot(layout: TreeRowLayout) -> usize {
        TreeRowLayout::ALL
            .iter()
            .position(|&known| known == layout)
            .expect("TreeRowLayout::ALL перечисляет все сочетания")
    }

    pub fn get(&self, layout: TreeRowLayout) -> &[PlantedTree] {
        &self.0[Self::slot(layout)]
    }

    pub fn set(&mut self, layout: TreeRowLayout, trees: Vec<PlantedTree>) {
        self.0[Self::slot(layout)] = trees;
    }
}

/// Деревья карты — позиции и пороги появления **одним значением**.
///
/// Раньше это были два поля `MapData`: `trees: Vec<(Vec2, f32)>` и
/// `tree_appears_at: Vec<f32>`, обязанные быть «той же длины и того же
/// порядка». Инвариант держала проза, а оба поля были `pub` в типе, который
/// упомянут в трёх десятках файлов, — то есть жить ему было негде. Здесь его
/// держит тип: поля приватны, пополняется набор одним приватным `push`, и
/// разъехаться им нечем.
///
/// Здесь же и **правило префикса**: ползунок плотности показывает не фильтр, а
/// начало набора. Лес засаживается по потолку плотности, деревья отсортированы
/// по порогу появления, и шаг ползунка вверх обязан только добавлять деревья, а
/// не переставлять уже стоящие. Порог считается по номеру дерева внутри своего
/// массива (`(номер + 1) · TREE_AREA_PER_TREE / площадь`), поэтому каждый лес
/// отдаёт ровно свою долю, даже если засаживался до упора и не добрал
/// запрошенного (см. `planting.rs`).
#[derive(Clone, Default, Debug, PartialEq)]
pub struct TreeSet {
    /// Центр и радиус кроны.
    positions: Vec<(Vec2, f32)>,
    /// На какой плотности (`TreeStyle::density`) появляется каждое, по
    /// возрастанию.
    appears_at: Vec<f32>,
}

impl TreeSet {
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Весь набор: центр и радиус каждого дерева, по возрастанию порога.
    pub fn positions(&self) -> &[(Vec2, f32)] {
        &self.positions
    }

    /// Сколько деревьев видно при этой плотности — **префикс, а не фильтр**
    /// (см. док типа). Прореживание от этого монотонно: шаг ползунка вверх
    /// только добавляет деревья, уже стоящие не переезжают.
    ///
    /// Породе прореживание ортогонально: её решает поле хвои по координатам
    /// ствола, так что доля хвои в прореженном наборе та же, а дерево при
    /// движении ползунка породу не меняет.
    pub fn visible_count(&self, density: f32) -> usize {
        self.appears_at.partition_point(|&at| at <= density)
    }

    /// Видимый при этой плотности префикс набора.
    pub fn visible(&self, density: f32) -> &[(Vec2, f32)] {
        &self.positions[..self.visible_count(density)]
    }

    /// Порог появления дерева `index` — тестам.
    #[cfg(test)]
    pub fn appears_at(&self, index: usize) -> f32 {
        self.appears_at[index]
    }

    /// Все пороги подряд — тестам, которые проверяют их возрастание.
    #[cfg(test)]
    pub fn thresholds(&self) -> &[f32] {
        &self.appears_at
    }

    /// Набор из готовых посадок — **тестам**. В игре его собирает только
    /// [`PlantedTrees::compose`], и это ровно то, ради чего поля приватны:
    /// сложить два массива разной длины больше негде.
    #[cfg(test)]
    pub(crate) fn of(trees: impl IntoIterator<Item = PlantedTree>) -> Self {
        let mut set = Self::default();
        for tree in trees {
            set.push(tree);
        }
        set
    }

    fn clear(&mut self) {
        self.positions.clear();
        self.appears_at.clear();
    }

    fn reserve(&mut self, additional: usize) {
        self.positions.reserve(additional);
        self.appears_at.reserve(additional);
    }

    /// Единственная дверь внутрь: [`PlantedTrees::compose`] пополняет набор, и
    /// это ровно то, ради чего поля приватны.
    fn push(&mut self, (position, radius, at): PlantedTree) {
        self.positions.push((position, radius));
        self.appears_at.push(at);
    }
}

/// Что входит в собранный набор: раскладка аллей и какие источники деревьев
/// включены. Тумблеры панелей выключают источник целиком — сборка та же,
/// выключенное слагаемое пустое.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeCompose {
    pub layout: TreeRowLayout,
    /// Лесные массивы.
    pub woods: bool,
    /// Аллеи выбранной раскладки.
    pub rows: bool,
    /// Одиночные деревья из OSM-нод.
    pub standalone: bool,
}

impl Default for TreeCompose {
    fn default() -> Self {
        Self {
            layout: TreeRowLayout::default(),
            woods: true,
            rows: true,
            standalone: true,
        }
    }
}

/// Посаженные деревья города: три источника и набор [`TreeSet`], собранный из
/// них под [`TreeCompose`].
///
/// Источники отсортированы по порогу появления (одиночные — все с нулевым), и
/// сборка остаётся слиянием, а не сортировкой: префикс по плотности
/// ([`TreeSet::visible_count`]) обязан оставаться монотонным, иначе шаг ползунка
/// вверх убирал бы деревья.
///
/// Поля приватны по той же причине, что и у [`TreeSet`]: набор и признак, под
/// какой состав он собран, не могут разъехаться — их пишет одна сборка.
#[derive(Clone, Debug, Default)]
pub struct PlantedTrees {
    standalone: Vec<PlantedTree>,
    woods: Vec<PlantedTree>,
    /// Аллеи под каждую раскладку ([`RowTrees`]).
    rows: RowTrees,
    composed_for: TreeCompose,
    set: TreeSet,
}

impl PlantedTrees {
    /// Набор из того, что посадила посадка ([`super::planting::plant_trees`]),
    /// под состав `compose` — в потоке загрузки это состав по снимку ручек.
    pub(crate) fn planted(planted: Planted, compose: TreeCompose) -> Self {
        let Planted {
            standalone,
            woods,
            rows,
            ..
        } = planted;
        let mut trees = Self {
            standalone,
            woods,
            rows,
            ..Self::default()
        };
        trees.compose(compose);
        trees
    }

    /// Деревья, собранные в набор как лес, — **тестам**: им нужен готовый
    /// набор, а не посадка.
    #[cfg(test)]
    pub(crate) fn of(trees: impl IntoIterator<Item = PlantedTree>) -> Self {
        Self::planted(
            Planted {
                standalone: Vec::new(),
                woods: trees.into_iter().collect(),
                rows: RowTrees::default(),
                asked: 0,
            },
            TreeCompose::default(),
        )
    }

    /// Собранный набор — то, что читают рендер, тени, поле хвои и инспектор.
    pub fn set(&self) -> &TreeSet {
        &self.set
    }

    /// Состав, под который собран набор.
    pub fn composed_for(&self) -> TreeCompose {
        self.composed_for
    }

    /// Пересобрать набор под `compose`, если он под ним ещё не собран.
    /// Отвечает, пересобирал ли: тот, кто вслед за сборкой пересчитывает
    /// производное от набора (поле хвои), по ответу «нет» пропускает и его.
    pub fn recompose(&mut self, compose: TreeCompose) -> bool {
        if self.composed_for == compose {
            return false;
        }
        self.compose(compose);
        true
    }

    /// Собрать [`Self::set`] из включённых источников: одиночные деревья, лес и
    /// аллеи выбранной раскладки.
    fn compose(&mut self, compose: TreeCompose) {
        // разбор по полям, а не `self.…`: аллеи читаются, пока выход пишется
        let Self {
            standalone,
            woods,
            rows: by_layout,
            set,
            ..
        } = self;
        let empty: &[PlantedTree] = &[];
        let rows: &[PlantedTree] = if compose.rows {
            by_layout.get(compose.layout)
        } else {
            empty
        };
        let woods: &[PlantedTree] = if compose.woods { woods } else { empty };
        let standalone: &[PlantedTree] = if compose.standalone {
            standalone
        } else {
            empty
        };

        set.clear();
        set.reserve(standalone.len() + woods.len() + rows.len());

        // одиночные первыми: у всех порог 0, ниже любого лесного, и на равных
        // порогах с OSM-аллеями они и раньше стояли впереди
        for &tree in standalone {
            set.push(tree);
        }

        let (mut wood, mut row) = (0, 0);
        while wood < woods.len() || row < rows.len() {
            // при равных порогах первым идёт лес — порядок должен быть
            // детерминированным, иначе поле хвои и оттенки крон разъезжаются
            let take_wood = match (woods.get(wood), rows.get(row)) {
                (Some(&(.., wood_at)), Some(&(.., row_at))) => wood_at <= row_at,
                (Some(_), None) => true,
                _ => false,
            };
            let &tree = if take_wood {
                wood += 1;
                &woods[wood - 1]
            } else {
                row += 1;
                &rows[row - 1]
            };
            set.push(tree);
        }

        self.composed_for = compose;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Источники с набором, собранным по составу по умолчанию.
    fn sources(
        standalone: Vec<PlantedTree>,
        woods: Vec<PlantedTree>,
        rows: RowTrees,
    ) -> PlantedTrees {
        PlantedTrees::planted(
            Planted {
                standalone,
                woods,
                rows,
                asked: 0,
            },
            TreeCompose::default(),
        )
    }

    /// Лес из `count` деревьев вдоль x, порог растёт на 0.25 от дерева к дереву.
    fn wood(count: usize) -> Vec<PlantedTree> {
        (0..count)
            .map(|i| (Vec2::new(i as f32 * 10.0, 0.0), 3.0, 0.5 + i as f32 * 0.25))
            .collect()
    }

    /// Одиночные деревья вдоль x на `y = 100`, все с порогом 0.
    fn standalone(count: usize) -> Vec<PlantedTree> {
        (0..count)
            .map(|i| (Vec2::new(i as f32 * 10.0, 100.0), 3.0, 0.0))
            .collect()
    }

    /// Аллеи по умолчанию — деревья вдоль y с шагом порога 0.25 от `first`.
    fn rows(first: f32, count: usize) -> RowTrees {
        let mut rows = RowTrees::default();
        rows.set(
            TreeRowLayout::default(),
            (0..count)
                .map(|i| {
                    (
                        Vec2::new(200.0, i as f32 * 10.0),
                        3.0,
                        first + i as f32 * 0.25,
                    )
                })
                .collect(),
        );
        rows
    }

    /// Одиночные деревья идут в общем массиве первыми, и массив остаётся
    /// отсортированным по порогу — на этом стоит префикс плотности.
    #[test]
    fn standalone_trees_lead_the_planted_array() {
        let trees = sources(standalone(1), wood(3), RowTrees::default());
        let set = trees.set();
        assert_eq!(set.len(), 4);
        assert_eq!(set.positions()[0].0, Vec2::new(0.0, 100.0));
        assert_eq!(set.appears_at(0), 0.0);
        assert!(
            set.thresholds().windows(2).all(|pair| pair[0] <= pair[1]),
            "пороги обязаны идти по возрастанию: {:?}",
            set.thresholds()
        );
    }

    /// Тумблер источника выключает своё слагаемое и не трогает чужие.
    #[test]
    fn compose_toggles_exclude_sources() {
        let mut trees = sources(standalone(1), wood(4), rows(0.3, 2));

        trees.compose(TreeCompose {
            standalone: false,
            ..TreeCompose::default()
        });
        assert_eq!(trees.set().len(), 6);

        trees.compose(TreeCompose {
            woods: false,
            ..TreeCompose::default()
        });
        assert_eq!(trees.set().len(), 3);

        trees.compose(TreeCompose {
            rows: false,
            ..TreeCompose::default()
        });
        assert_eq!(trees.set().len(), 5);

        trees.compose(TreeCompose {
            woods: false,
            standalone: false,
            rows: false,
            ..TreeCompose::default()
        });
        assert!(trees.set().is_empty());
    }

    /// Лес и аллеи сливаются по порогу; на равных первым идёт лес — порядок
    /// детерминирован, иначе поле хвои и оттенки крон разъезжались бы.
    #[test]
    fn the_wood_leads_the_rows_on_equal_thresholds() {
        // лес: 0.5, 0.75, 1.0; аллея: 0.75, 1.0 — на равных (0.75 и 1.0) лес впереди
        let trees = sources(Vec::new(), wood(3), rows(0.75, 2));
        let set = trees.set();
        // лес стоит на x = 0, 10, 20; аллея — на x = 200
        let along_x = |i: usize| set.positions()[i].0.x;
        assert_eq!(
            (0..5).map(along_x).collect::<Vec<_>>(),
            [0.0, 10.0, 200.0, 20.0, 200.0]
        );
        assert_eq!(set.thresholds(), [0.5, 0.75, 0.75, 1.0, 1.0]);
    }

    /// Набор, собранный под тем же составом, не пересобирается — а под другим
    /// пересобирается, и признак состава едет вслед за ним.
    #[test]
    fn recompose_skips_the_composition_it_was_built_for() {
        let mut trees = sources(Vec::new(), wood(4), rows(0.3, 2));
        let before = trees.set().clone();

        assert!(!trees.recompose(TreeCompose::default()));
        assert_eq!(trees.set(), &before);
        assert_eq!(trees.composed_for(), TreeCompose::default());

        let sparse = TreeCompose {
            rows: false,
            ..TreeCompose::default()
        };
        assert!(trees.recompose(sparse));
        assert_eq!(trees.set().len(), 4);
        assert_eq!(trees.composed_for(), sparse);
    }
}
