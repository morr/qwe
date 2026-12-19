//! Дорожный словарь модели: классы и значения `highway`, сама [`RoadLine`] с
//! её тротуарным профилем, закон стоянки у бордюра, форма дорог
//! ([`RoadShape`]), закон плитки обочины ([`paved_verge`]) и узловое сырьё
//! этапов узла — [`RoadNode`] и [`RoadArea`].

use glam::Vec2;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadClass {
    Street,
    Alley,
}

/// Значение `highway` дороги — то, из чего выводится её сечение
/// (`network::sections`) и по чему ways склеиваются в улицы: у
/// продолжения тот же класс. Съезды (`*_link`) — свой класс, а не класс
/// дороги, к которой они ведут: съезд уходит вбок, и продолжением главной
/// его считать нельзя.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Highway {
    Motorway,
    Trunk,
    Primary,
    Secondary,
    Tertiary,
    MotorwayLink,
    TrunkLink,
    PrimaryLink,
    SecondaryLink,
    TertiaryLink,
    Residential,
    Unclassified,
    LivingStreet,
    /// Дворовый проезд, въезд, проезд стоянки.
    Service,
    /// Всё аллейное (`footway|path|pedestrian|cycleway|steps|track`) — одним
    /// классом: сечения у дорожки нет, а склейка в улицы ей не нужна.
    Path,
}

impl Highway {
    /// Проезжая часть улицы: несёт тротуар, разметку и машины. Дворовый
    /// проезд — нет, как бы широк он ни был; дорожка — тем более.
    pub fn is_street(self) -> bool {
        !matches!(self, Self::Service | Self::Path)
    }

    pub fn is_link(self) -> bool {
        matches!(
            self,
            Self::MotorwayLink
                | Self::TrunkLink
                | Self::PrimaryLink
                | Self::SecondaryLink
                | Self::TertiaryLink
        )
    }

    /// Класс без связки: `X_link` → `X`, остальные как есть. Съезды от конца
    /// проспекта — связки его класса, и развилка на них — развилка той же
    /// дороги (Белгород, Победы, R34).
    pub fn family(self) -> Self {
        match self {
            Self::MotorwayLink => Self::Motorway,
            Self::TrunkLink => Self::Trunk,
            Self::PrimaryLink => Self::Primary,
            Self::SecondaryLink => Self::Secondary,
            Self::TertiaryLink => Self::Tertiary,
            other => other,
        }
    }
}

/// Дорога: осевая полилиния и ширина, выведенная из сечения
/// (`network::sections`), у дорожек — по классу.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadLine {
    pub points: Vec<Vec2>,
    pub width: f32,
    pub class: RoadClass,
    /// Значение `highway` — см. [`Highway`].
    pub highway: Highway,
    /// `bridge=yes` — по такой дороге прорезается проходимый коридор через воду.
    pub bridge: bool,
    /// Арка: проезд/проход сквозь здание (`tunnel=building_passage`,
    /// `covered=building_passage|yes`). По такой дороге прорезается проходимый
    /// коридор сквозь уже заблокированное здание.
    pub passage: bool,
    /// Одностороннее движение (`oneway=*`, кольцо). У такой улицы нет осевой
    /// между встречными потоками — только границы полос, а машины паркуются
    /// одним рядом, справа по ходу. Порядок `points` **совпадает с
    /// направлением потока**: `oneway=-1` развёрнут при разборе.
    pub oneway: bool,
    /// Тег `junction=roundabout|circular`. Спрашивают не его, а
    /// [`RoadLine::is_roundabout`]: кольцо бывает и без тега.
    pub roundabout: bool,
    /// Число полос в обе стороны. Из разбора выходит тег (`lanes`, иначе
    /// `lanes:forward` + `lanes:backward`), а проход сечений
    /// (`network::sections`) проставляет его каждой проезжей
    /// дороге и проезду: без тега — от соседей по улице, иначе по классу.
    /// `None` остаётся у дорожек и у дорог, собранных тестом руками; их
    /// дефолт по ширине считает модель ([`Self::lanes`]), не потребитель.
    pub lanes: Option<u8>,
    /// Сколько из [`Self::lanes`] двусторонней дороги идут **против** хода
    /// точек: `lanes:backward`, иначе `lanes` − `lanes:forward`. Где встаёт
    /// осевая: между потоками, а не посреди полотна, — при `lanes=5,
    /// lanes:forward=3` на границе третьей полосы. Проход сечений сверяет его
    /// с итоговым числом полос и дописывает участкам без тега от соседа по
    /// улице с тем же числом; `None` — не известно (делит потребитель,
    /// `roads::paint::axis_offset`) или дорога односторонняя.
    pub lanes_backward: Option<u8>,
    /// Проезд стоянки (`service=parking_aisle`) — полоса, по которой машина
    /// подъезжает к месту, и **единственная дорога, которую читает раскладка
    /// мест** (`map::parking`): ряды ложатся по обе стороны от неё. Рисуется
    /// как любой `service`, да и то под асфальтом самой стоянки.
    pub parking_aisle: bool,
    /// Манёвры полос по `turn:lanes`: `[по ходу точек, против]`, полосы слева
    /// направо по ходу движения. Пусто — тега нет. У односторонней — только
    /// первое (порядок точек и есть поток); у двусторонней общий `turn:lanes`
    /// без направления не читается — чьи это полосы, не сказано.
    pub turns: [Vec<LaneTurn>; 2],
    /// Разметка полос на проезжей части: `false` — `lane_markings=no`, у
    /// улицы нет ни осевой, ни границ полос (зебры и стоп-линии узла это не
    /// снимает). Без тега — `true`: есть ли линии, решает число полос.
    pub lane_markings: bool,
    /// Откуда у улицы тротуар `[слева, справа]` по ходу точек — см.
    /// [`SidewalkSide`]: по `sidewalk=*`, по классу и застройке, или его нет.
    /// Проезду и дорожке тротуар не положен и так
    /// (`map::roads::is_carriageway`), это поле его не добавляет.
    pub sidewalks: [SidewalkSide; 2],
    /// **Обочина** `[слева, справа]` по ходу точек, м: у стороны мощёной
    /// улицы, вдоль которой идёт отдельно замапленная мощёная дорожка, — от
    /// кромки до её оси
    /// (`crates/qwe_osm_loader/src/parse/verges.rs::measure_footways_beside_streets`),
    /// с полосой тротуара или без; ноль — нет.
    /// Только рисунок: плитка под зеленью (`map::roads`), навмеш и дома её не
    /// читают.
    pub verges: [f32; 2],
    /// Обочина **по месту** `[слева, справа]`: `(метров по точкам, обочина)`
    /// у каждой пробы стороны, нашедшей дорожку, по возрастанию. Дорожка
    /// уходит от улицы и подходит к ней — у угла перекрёстка она
    /// заворачивает, — и обочина постоянной ширины (медиана [`Self::verges`])
    /// оставляла между собой и дорожкой клин голой земли (Тула, витрина 02).
    /// Пусто — обочина постоянная; читать через [`Self::verge_at`].
    pub verge_profile: [Vec<(f32, f32)>; 2],
    /// Стоянка у бордюра `[слева, справа]` по ходу точек — по `parking:*`.
    /// Что делать с [`KerbParking::Untagged`], решает правило
    /// ([`kerb_parking`]), не разбор.
    pub parking: [KerbParking; 2],
    /// Покрытие дорожки ([`RoadClass::Alley`]): мощёная рисуется плиткой
    /// тротуара, грунтовая — песчаной тропинкой. Из разбора выходит тег
    /// `surface` и то, что следует из вида дорожки (`footway=sidewalk`,
    /// `steps` — мощёные, `path`/`track` — грунтовые); `None` у дорожки без
    /// тега решает проход по окружению (`parse::pavements::infer_pavements`). У улицы
    /// это только тег `surface`: грунтовая ([`RoadLine::is_unpaved_street`])
    /// рисуется грунтом без разметки, без тега — асфальтом; `None` у
    /// дорожки, собранной тестом руками, рисуется тропинкой, как до поля.
    pub pavement: Option<Pavement>,
    /// OSM id элемента выгрузки; `None` — сгенерировано разбором или карта
    /// собрана тестом. Проба точки (`map/inspect.rs`) печатает его хвостом
    /// `#id` — от находки к тегам ведёт `tools/osm_near --id`.
    pub osm_id: Option<u64>,
}

/// Полоса не у́же этого, м. У разобранной улицы ширина выведена из самих
/// полос (`network::sections`), и зажим ничего не режет; он
/// остался для дорог, собранных руками, где `lanes=6` может прийти на
/// десятиметровую ленту.
const MIN_LANE_WIDTH: f32 = 2.5;
/// Полос по умолчанию, когда тега `lanes` нет: двусторонней улице — по паре
/// на каждые 7 м ширины (8 и 10 м — две полосы, 12 и 16 — четыре),
/// односторонней — по полосе на 4.5 м (8 м — одна, без линий; 16 — три).
const TWOWAY_METERS_PER_LANE_PAIR: f32 = 7.0;
const ONEWAY_METERS_PER_LANE: f32 = 4.5;

impl RoadLine {
    /// Число полос проезжей части: тег ([`Self::lanes`]), а у дороги без него
    /// (дорожки и собранная тестом руками) — дефолт по ширине, и не больше,
    /// чем влезает по [`MIN_LANE_WIDTH`]. `None`-поле решает модель, а не
    /// потребитель: ответ живёт рядом с полем. Кольцо — как любая улица:
    /// разрывы на въездах даёт краска узла, и линия двухполосного кольца
    /// идёт между ними.
    pub fn lanes(&self) -> u8 {
        let most = ((self.width / MIN_LANE_WIDTH).floor() as u8).max(1);
        let lanes = match self.lanes {
            Some(lanes) => lanes,
            None if self.oneway => (self.width / ONEWAY_METERS_PER_LANE).floor() as u8,
            None => 2 * (self.width / TWOWAY_METERS_PER_LANE_PAIR).round() as u8,
        };
        lanes.clamp(1, most)
    }

    /// Самая широкая проба обочины стороны: [`Self::verges`] против всех проб
    /// [`Self::verge_profile`] — по ней ступень зума решает, рисуется ли
    /// сторона вовсе: всплеск профиля выше медианы значит то же, что
    /// постоянная широкая обочина.
    pub fn verge_widest(&self, side: usize) -> f32 {
        self.verge_profile[side]
            .iter()
            .fold(self.verges[side], |widest, &(_, width)| widest.max(width))
    }

    /// Обочина стороны `side` в `along` метрах по точкам: по
    /// [`Self::verge_profile`] — между пробами по прямой, за крайними — как у
    /// крайней; без профиля — постоянная [`Self::verges`]; ноль — обочины нет.
    pub fn verge_at(&self, side: usize, along: f32) -> f32 {
        if self.verges[side] <= 0.0 {
            return 0.0;
        }
        let profile = &self.verge_profile[side];
        let (Some(&(first_at, first)), Some(&(last_at, last))) = (profile.first(), profile.last())
        else {
            return self.verges[side];
        };
        if along <= first_at {
            return first;
        }
        if along >= last_at {
            return last;
        }
        let next = profile.partition_point(|&(at, _)| at <= along);
        let ((from_at, from), (to_at, to)) = (profile[next - 1], profile[next]);
        let t = (along - from_at) / (to_at - from_at).max(f32::EPSILON);
        from + (to - from) * t
    }

    /// Грунтовая улица или проезд (`surface=unpaved|gravel|ground|dirt|…`):
    /// своим слоем под асфальтом, без линий краски и без стоп-линии по
    /// рангу узла (`map::roads`). Тротуара без тега у неё нет и так
    /// (`crates/qwe_osm_loader/src/parse/tags.rs::untagged_sidewalks`).
    pub fn is_unpaved_street(&self) -> bool {
        self.class == RoadClass::Street && self.pavement == Some(Pavement::Unpaved)
    }

    /// Мощёная дорожка — рисуется в слое тротуаров его плиткой, а не
    /// песчаной тропинкой (`map::roads`).
    pub fn is_paved_path(&self) -> bool {
        self.class == RoadClass::Alley && self.pavement == Some(Pavement::Paved)
    }
}

/// Покрытие дорожки — см. [`RoadLine::pavement`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pavement {
    /// Асфальт, плитка, бетон, брусчатка, настил — рисуется тротуаром.
    Paved,
    /// Грунт, гравий, утоптанная земля — песчаная парковая тропинка.
    Unpaved,
}

/// Откуда у одной стороны улицы тротуар — решение разбора, которое после него
/// не теряется: `sidewalk=no` и «снято по застройке» различимы по тому, был
/// ли тег.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SidewalkSide {
    /// Тротуар по тегу `sidewalk*` (`both|left|right|yes`).
    Tagged,
    /// Тега нет — тротуар по правдоподобию: улица с твёрдым покрытием, и
    /// застройка вокруг не отняла его (`parse::infer_sidewalks`).
    Inferred,
    /// Тротуара нет: `sidewalk=no|none|separate` (отдельный footway рисуется
    /// сам), грунтовая улица без тега или застройка вокруг ниже городской.
    None,
}

impl SidewalkSide {
    /// Есть ли тротуар с этой стороны — неважно, откуда.
    pub fn is_present(self) -> bool {
        self != Self::None
    }
}

/// Стоянка вдоль одной стороны улицы по `parking:<side>` (схема 2022 г.).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum KerbParking {
    /// Тега нет.
    #[default]
    Untagged,
    /// `lane`, `on_kerb`, `half_on_kerb`, `shoulder`, `yes` — машины у бордюра на
    /// проезжей части.
    Lane,
    /// `street_side` — карман: асфальт вне проезжей части, в тротуаре.
    Pocket,
    /// `no`, `separate`, или запрет остановки / стоянки
    /// (`parking:<side>:restriction=no_stopping|no_parking|no_standing`).
    No,
}

/// Куда можно из полосы (`turn:lanes`): `slight_*` и `sharp_*` — те же
/// поворот, `merge_to_*` и пустое значение — прямо, `reverse` — никуда.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct LaneTurn {
    pub left: bool,
    pub through: bool,
    pub right: bool,
}

impl RoadLine {
    /// Кольцевая развязка — одностороннее кольцо, к которому улицы подходят
    /// торцами: **тег или форма**.
    ///
    /// Форма — потому что тега сплошь и рядом нет: в тульском кэше 12 way с
    /// `junction=roundabout` и ни одного замкнутого среди них (кольцо там
    /// разрезано на дуги), а большое кольцо у ТРЦ «Макси» (way 397005605) —
    /// наоборот, замкнутый `oneway=yes` без тега. По одному тегу оно
    /// получало две полосы разметки с износом — то, чего на кольце не рисуют,
    /// — и ряд припаркованных машин по кругу.
    ///
    /// Форма читается по **сырым** точкам OSM, а не по нарисованной оси:
    /// сглаживание концов не двигает, но зависеть от стиля рисования это
    /// свойство дороги не должно.
    pub fn is_roundabout(&self) -> bool {
        self.roundabout || (self.oneway && crate::shapes::is_ring(&self.points))
    }

    /// Прорезает ли дорога навмеш: мост (`bridge`) — коридор через воду, арка
    /// (`passage`) — сквозь дом. Точки такой дороги — навмеша, и рисовальщик
    /// её ось не трогает: не сглаживает, не стягивает в пару, не вписывает в
    /// кольцо, не режет под клин и не стежёт — мост кончается ровным срезом
    /// бордюра, арка приколота к стенам дома.
    pub fn carves_navmesh(&self) -> bool {
        self.bridge || self.passage
    }

    /// Дорога **в одном уровне с землёй**: улица по классу, не мост (висит в
    /// воздухе) и не арка (проход сквозь дом занимает чужую землю). Проезд
    /// (`Highway::Service`) — тоже: он лежит на земле, как улица, — переезду
    /// (`map::rail`) и подъезду к месту стоянки (`map::parking`) проезд
    /// нужен, поэтому `Highway::is_street` здесь **не проверяется намеренно**:
    /// уличность — добавка [`Self::is_carriageway`], не часть уровня земли.
    ///
    /// Решётка трёх предикатов дороги — они пересекаются, но не вкладываются:
    /// [`Self::carves_navmesh`] — мост и арка любого класса; эта — улица на
    /// земле; [`Self::is_carriageway`] — проезжая часть улицы, мост включён.
    /// Мост — проезжая часть мимо земли, проезд — земля мимо проезжей части.
    pub fn is_at_grade(&self) -> bool {
        self.class == RoadClass::Street && !self.bridge && !self.passage
    }

    /// Проезжая часть улицы — то, что несёт тротуар и разметку и участвует в
    /// перекрёстках: улица по классу ([`Highway::is_street`] — не дворовый
    /// проезд), не арка (`passage` идёт сквозь дом). Мост — тоже: улица через
    /// реку не теряет полос.
    ///
    /// Решает **класс, а не ширина**: пока ширина шла по классу, порог в 8 м
    /// был тем же классом другими словами, но ширина из сечения
    /// (`network::sections`) у двухполосной улицы — 7.6 м, у однополосной
    /// односторонней — 4.3, и порог по ширине отнял бы у них тротуар.
    pub fn is_carriageway(&self) -> bool {
        self.class == RoadClass::Street && !self.passage && self.highway.is_street()
    }

    /// Тротуар дороги как он есть на карте — одно решение для разбора и
    /// рендера. Считается от текущей `width`, а не хранится: клоны переездов
    /// и дуг колец (`map::roads`) меняют ширину, и хранимая полоса устарела бы.
    pub fn sidewalk(&self) -> SidewalkProfile {
        SidewalkProfile {
            sides: self.sidewalks.map(SidewalkSide::is_present),
            band: self.is_carriageway().then(|| sidewalk_band(self.width)),
        }
    }

    /// Толщина бордюра этого моста, м.
    pub fn curb_width(&self) -> f32 {
        bridge_curb_width(self.width)
    }

    /// Полуширина всей мостовой полосы: настил + бордюр. Ею меряют «накрыт ли
    /// сосед лентой моста» и щуп сетки, и разность меша; рендер рисует
    /// бордюрную подложку шириной `2 × curb_reach`.
    pub fn curb_reach(&self) -> f32 {
        self.width / 2.0 + self.curb_width()
    }
}

/// Улица, вдоль которой паркуются: настоящая проезжая часть — то же
/// [`RoadLine::is_carriageway`], которым отбирает тротуары и разметку слой
/// дорог, — но не мост (на мосту не стоят) и не кольцо (по кольцу едут, а не
/// паркуются). Разметке мост и кольцо нужны, машинам нет, поэтому оба
/// условия здесь, а не внутри предиката.
pub fn parkable(road: &RoadLine) -> bool {
    road.is_carriageway() && !road.bridge && !road.is_roundabout()
}

/// Стоянка стороны `side` (`0` — слева по ходу точек, `1` — справа): тег или
/// правило. Правило — по классу: на магистрали машина на полосе мешает
/// движению, и её место в кармане, если есть тротуар, в который его врезать;
/// на автомагистрали и съездах развязок не стоят вовсе.
pub fn kerb_parking(road: &RoadLine, side: usize) -> KerbParking {
    match road.parking[side] {
        KerbParking::Untagged => match road.highway {
            Highway::Motorway => KerbParking::No,
            highway if highway.is_link() => KerbParking::No,
            Highway::Trunk | Highway::Primary | Highway::Secondary => {
                if road.sidewalk().sides()[side] {
                    KerbParking::Pocket
                } else {
                    KerbParking::No
                }
            }
            _ => KerbParking::Lane,
        },
        tagged => tagged,
    }
}

/// Дорога, что рвёт ряд у бордюра, встретившись с улицей: проезжая часть или
/// проезд — всё, по чему ездят, кроме дорожек. Проезжие части
/// ([`RoadLine::is_carriageway`]) — все среди них: на этом слой дорог строит
/// узлы разметки из тех же узлов.
pub fn is_row_participant(road: &RoadLine) -> bool {
    road.highway != Highway::Path
}

/// Ширина полосы улицы, м. Проезд уже на столько же, на сколько дефолтная
/// улица шире его дефолта (3.3 против 3.0).
pub const LANE_WIDTH_MIN: f32 = 2.75;
pub const LANE_WIDTH_MAX: f32 = 3.75;
pub const LANE_WIDTH_STEP: f32 = 0.05;
pub const LANE_WIDTH_DEFAULT: f32 = 3.3;
/// Длина клина на метр разницы ширин, м.
pub const TAPER_MIN: f32 = 5.0;
pub const TAPER_MAX: f32 = 20.0;
pub const TAPER_STEP: f32 = 1.0;
/// Насколько ось может уйти от точек OSM, м; `0` — ось как в OSM.
pub const CURVE_TOLERANCE_MIN: f32 = 0.0;
pub const CURVE_TOLERANCE_MAX: f32 = 5.0;
pub const CURVE_TOLERANCE_STEP: f32 = 0.5;
/// Зазор между половинами разделённой улицы, до которого между ними асфальт
/// с двойной сплошной, м; шире — газон с бордюром.
pub const MEDIAN_GAP_MIN: f32 = 1.0;
pub const MEDIAN_GAP_MAX: f32 = 6.0;
pub const MEDIAN_GAP_STEP: f32 = 0.5;
/// Множитель таблицы радиусов бордюра по классам (`roads/corners.rs`).
pub const CORNER_RADIUS_MIN: f32 = 0.5;
pub const CORNER_RADIUS_MAX: f32 = 2.0;
pub const CORNER_RADIUS_STEP: f32 = 0.1;

/// Форма дорог — то, что двигает геометрию, а не краску: ширина полосы,
/// длина клина между сечениями, допуск оси, зазор разделительной и радиус
/// скругления бордюра.
///
/// Данные, а не ресурс, и их читают обе половины карты: разбор — ширину
/// полосы (ширина дороги идёт из сечения, а по ширине двигаются дома, дворы
/// и стоянки), рисование — все пять чисел (оси, пары, узлы, скругления и
/// ряд машин). Ползунки панели — не здесь: игра держит свой ресурс настроек
/// и превращает его в эту структуру. Значения вне шкалы (старый
/// `settings.toml`, BRP) обрезаются на чтении — геттерами; не-число (`nan` в
/// `settings.toml`) читается значением по умолчанию.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct RoadShape {
    pub lane_width: f32,
    pub taper: f32,
    pub curve_tolerance: f32,
    pub median_gap: f32,
    pub corner_radius: f32,
}

impl Default for RoadShape {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl RoadShape {
    /// Форма по умолчанию: полоса 3.3 м, клин 10 м/м, допуск оси 3 м, зазор
    /// разделительной 3 м, радиус угла 1.0. Константой — входы разбора
    /// (`ParseKnobs::DEFAULT`) нужны константой.
    pub const DEFAULT: Self = Self {
        lane_width: LANE_WIDTH_DEFAULT,
        taper: 10.0,
        curve_tolerance: 3.0,
        median_gap: 3.0,
        corner_radius: 1.0,
    };

    pub fn lane_width(&self) -> f32 {
        scaled(
            self.lane_width,
            LANE_WIDTH_MIN,
            LANE_WIDTH_MAX,
            Self::DEFAULT.lane_width,
        )
    }

    pub fn taper(&self) -> f32 {
        scaled(self.taper, TAPER_MIN, TAPER_MAX, Self::DEFAULT.taper)
    }

    pub fn curve_tolerance(&self) -> f32 {
        scaled(
            self.curve_tolerance,
            CURVE_TOLERANCE_MIN,
            CURVE_TOLERANCE_MAX,
            Self::DEFAULT.curve_tolerance,
        )
    }

    pub fn median_gap(&self) -> f32 {
        scaled(
            self.median_gap,
            MEDIAN_GAP_MIN,
            MEDIAN_GAP_MAX,
            Self::DEFAULT.median_gap,
        )
    }

    pub fn corner_radius(&self) -> f32 {
        scaled(
            self.corner_radius,
            CORNER_RADIUS_MIN,
            CORNER_RADIUS_MAX,
            Self::DEFAULT.corner_radius,
        )
    }
}

/// Число ручки в шкале `min..=max`: вне шкалы — край, не-число — `fallback`.
/// `f32::clamp` не-число пропускает как есть, а `nan` из `settings.toml` (TOML
/// его умеет) ложился шириной NaN во все сечения улиц.
fn scaled(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(min, max)
    }
}

/// Доля ширины улицы на тротуар с каждой стороны и её пределы, м: у
/// магистрали в 16 м тротуар в 3 м, у жилой улицы в 8 м — 1.8 м.
const SIDEWALK_SHARE: f32 = 0.22;
pub const SIDEWALK_WIDTH_RANGE: std::ops::RangeInclusive<f32> = 1.2..=3.0;

/// Ширина тротуара с одной стороны проезжей части шириной `road_width`, м —
/// без вопроса, есть ли у дороги тротуар вообще (это [`RoadLine::sidewalk`]).
pub fn sidewalk_band(road_width: f32) -> f32 {
    (road_width * SIDEWALK_SHARE).clamp(*SIDEWALK_WIDTH_RANGE.start(), *SIDEWALK_WIDTH_RANGE.end())
}

/// Обочина шире этого, м, — газон, а не плитка ([`paved_verge`]): у
/// многоэтажки между бордюром и тротуаром лежит газон, а сплошная плитка в
/// пятнадцать метров до дома «заливала улицу бетоном» (Фрунзе в Туле,
/// районный кадр d2). Уже — плитка до дорожки, как у углов центра.
pub const VERGE_PAVED_MAX: f32 = 4.0;
/// Полоса плитки у бордюра перед газоном широкой обочины, м.
pub const VERGE_KERB: f32 = 0.5;

/// Сколько обочины шириной `verge` мостится плиткой от кромки: узкая —
/// целиком, широкая — полосой [`VERGE_KERB`] у бордюра, а газон под ней —
/// до дорожки. Плитку кладёт рисование (`roads::verges::push_verges`), и её
/// же вырезает из кварталов разбор (`parse::verges`): плитка обочины — не
/// двор.
///
/// **Ступенью, без перехода.** Плитка сходила на полосу у бордюра за 2 м
/// лишней ширины, и там, где дорожка медленно отходит от улицы, её кромка
/// шла косой через всю обочину — тонкий косой клин газона между плиткой и
/// дорожкой, а где профиль колебался у 4 м — зубцы (Орёл, витрина 03). Где
/// плитка кончается, решает рисование (`roads::verges::verge_runs`) — швом
/// поперёк улицы.
pub fn paved_verge(verge: f32) -> f32 {
    if verge <= VERGE_PAVED_MAX {
        verge
    } else {
        VERGE_KERB
    }
}

/// Кант — 8% ширины дороги в разумных пределах.
const CASING_SCALE: f32 = 0.08;
pub(crate) const CASING_RANGE: std::ops::RangeInclusive<f32> = 0.3..=1.0;

/// Бордюр моста — толще и темнее канта (12%), чтобы никогда с ним не
/// сливаться.
const BRIDGE_CURB_SCALE: f32 = 0.12;
pub(crate) const BRIDGE_CURB_RANGE: std::ops::RangeInclusive<f32> = 0.8..=2.0;

/// Толщина канта для ленты такой ширины, м. Общая с подложкой аллей
/// (`map::spawn`) и клиренсом посадки деревьев (`map/trees/planting/index.rs`
/// игры), чтобы кант везде на карте был одной толщины.
pub fn casing_width(width: f32) -> f32 {
    (width * CASING_SCALE).clamp(*CASING_RANGE.start(), *CASING_RANGE.end())
}

/// Толщина бордюра моста для дороги такой ширины, м. Бордюр не только
/// рисуется — он блокирует проходимость, и нарисованная полоса обязана
/// совпадать с заблокированной по построению: закон один и лежит в модели,
/// которую читают и рендер, и обе заливки навмеша.
pub fn bridge_curb_width(width: f32) -> f32 {
    (width * BRIDGE_CURB_SCALE).clamp(*BRIDGE_CURB_RANGE.start(), *BRIDGE_CURB_RANGE.end())
}

/// Тротуар одной дороги ([`RoadLine::sidewalk`]): по каким сторонам он стоит
/// и какой ширины полоса положена ей по классу. Отсюда три края, которые
/// читает разбор, — у каждого свой довод, сливать их нельзя.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SidewalkProfile {
    /// `[слева, справа]` по ходу точек — есть ли тротуар ([`SidewalkSide`]).
    sides: [bool; 2],
    /// Полоса по классу — у проезжей части ([`RoadLine::is_carriageway`]),
    /// мост включительно; у проезда и дорожки `None`.
    band: Option<f32>,
}

impl SidewalkProfile {
    /// Полоса по классу, тег не смотрит: край обочины у дома, бордюр стоянки.
    pub fn band(&self) -> Option<f32> {
        self.band
    }

    /// Тротуар с этой стороны `[слева, справа]` по ходу точек.
    pub fn on(&self, side: usize) -> Option<f32> {
        self.band.filter(|_| self.sides[side])
    }

    /// Тротуар хоть с одной стороны: у `sidewalk=no|separate` с обеих — нет.
    pub fn any(&self) -> Option<f32> {
        self.band.filter(|_| self.sides.contains(&true))
    }

    /// Тротуар с обеих сторон — по тегу или выведенный ([`SidewalkSide`]);
    /// ширину не спрашивает.
    pub fn both(&self) -> bool {
        self.sides == [true; 2]
    }

    /// `[слева, справа]` — есть ли тротуар по стороне.
    pub fn sides(&self) -> [bool; 2] {
        self.sides
    }

    /// **Край по карте** (mapped edge) — внешний край нарисованного полотна от
    /// оси: полуширина `half` плюс тротуар, если он есть хоть с одной
    /// стороны. Один на обе стороны и у одностороннего тротуара. К нему
    /// тянутся кварталы и стоянки (`parse::pull_areas_to_roads`,
    /// `crates/qwe_osm_loader/src/parse/lots.rs`).
    pub fn mapped_edge(&self, half: f32) -> f32 {
        half + self.any().unwrap_or_default()
    }

    /// **Край обочины** (verge edge) — полоса по классу с зазором: от него
    /// отодвигается дом (`parse::pull_houses_off_sidewalks`). Тег не смотрит:
    /// там, где тег тротуар снял, остаётся обочина. `None` у проезда.
    pub fn verge_edge(&self, half: f32, clearance: f32) -> Option<f32> {
        self.band.map(|band| half + band + clearance)
    }

    /// Ширина бордюра, которым дорога сквозь стоянку отделена от её асфальта:
    /// полоса по классу (тег не смотрит), а у проезда без неё — `default`
    /// (`parking::LOT_KERB`).
    pub fn kerb(&self, default: f32) -> f32 {
        self.band.unwrap_or(default)
    }

    /// **Край бордюра** (kerb edge) — полуширина `half` плюс [`Self::kerb`]:
    /// ближе этого к оси место на стоянке не встаёт.
    pub fn kerb_edge(&self, half: f32, default: f32) -> f32 {
        half + self.kerb(default)
    }
}

/// Дорожный узел из OSM — точка на оси улицы, про которую данные знают больше,
/// чем про соседние: где зебра, где светофор, кто уступает, где тупик
/// расширен в площадку. Разбор его только читает; рисует по нему дорога:
/// краска узла — зебры, светофоры, стоп-линии (`map::roads::node_paint`),
/// разрывы ряда машин и карманов у перехода (`map::roads::pockets`),
/// разворотная площадка в тупике (`map::roads`). Островки читает
/// `map::roads::islands`; мини-кольца пока не читает никто.
///
/// Позиция — там, где узел лежит в данных, то есть на оси way: переход — точка
/// пересечения оси тротуара с осью улицы, стоп-линию OSM ставит на ось перед
/// перекрёстком, площадку — на конец тупика.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RoadNode {
    pub pos: Vec2,
    pub kind: RoadNodeKind,
    /// OSM id элемента выгрузки; `None` — сгенерировано разбором или карта
    /// собрана тестом. Проба точки (`map/inspect.rs`) печатает его хвостом
    /// `#id` — от находки к тегам ведёт `tools/osm_near --id`.
    pub osm_id: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadNodeKind {
    /// `highway=crossing`. `signals` — `crossing=traffic_signals` или
    /// `crossing:signals=yes` (регулируемый переход); `island` —
    /// `crossing:island=yes` или `crossing=island` (островок посреди перехода);
    /// `marked` — снято только явным `crossing=unmarked` или
    /// `crossing:markings=no`: переход без тега вида (в Туле 111 из 801)
    /// считается размеченным, так правдоподобнее.
    Crossing {
        signals: bool,
        island: bool,
        marked: bool,
    },
    /// `highway=traffic_signals` — светофор узла, а не перехода.
    TrafficSignals,
    /// `highway=stop`.
    Stop,
    /// `highway=give_way`.
    GiveWay,
    /// `highway=mini_roundabout` — кольцо, нарисованное точкой.
    MiniRoundabout,
    /// `highway=turning_circle|turning_loop` — площадка разворота в тупике.
    TurningCircle,
    /// `traffic_calming=island` точкой — островок безопасности без контура.
    Island,
}

/// Площадь дороги, нарисованная маппером контуром: `area:highway=*` (покрытие
/// проезжей части или тротуара), `highway=*` + `area=yes` (площадь) и
/// `traffic_calming=island` контуром. Как и [`RoadNode`] — сырьё для этапов
/// узла, разбором не рисуется: `highway` + `area=yes` при этом по-прежнему
/// приходит и линией в [`MapData::roads`](super::MapData::roads), как приходил до v15.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadArea {
    /// Открытое кольцо (без повтора первой точки).
    pub outline: Vec<Vec2>,
    pub kind: RoadAreaKind,
    /// OSM id элемента выгрузки; `None` — сгенерировано разбором или карта
    /// собрана тестом. Проба точки (`map/inspect.rs`) печатает его хвостом
    /// `#id` — от находки к тегам ведёт `tools/osm_near --id`.
    pub osm_id: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadAreaKind {
    /// Проезжая часть: `area:highway` с классом улицы (`primary`, `service`,
    /// …) или `highway` такого класса с `area=yes`.
    Carriageway,
    /// Пешеходное: `footway`, `pedestrian`, `path`, `cycleway`, `steps` и
    /// прочее, что не проезжая часть.
    Walkway,
    /// Островок: `traffic_calming=island`, `area:highway=traffic_island`.
    Island,
}
