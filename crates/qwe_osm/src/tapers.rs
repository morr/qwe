//! **Клинья** — переход между сечениями там, где одна дорога кончается и её
//! соосно продолжает другая, а ширина у них разная: на шве улицы
//! (`network::sections`, число полос сменилось) и на продолжении через
//! границу улиц (`RoadNetwork::continuations` — другой класс, другая
//! односторонность). Более широкий way начинается не с полной ширины, а с
//! ширины соседа, и расходится до своей на длине «ручка `Taper` × разница
//! ширин» (10 м на метр по умолчанию). До этого ширина менялась ступенькой
//! прямо в узле.
//!
//! Здесь — сами клинья ([`Taper`], [`Tapers`]) и чистая геометрия над ними:
//! [`split`], [`fit`], [`wedge_run`]. Какие стыки берут клин и с каких
//! сторон — поиск по швам (`tapers/seams.rs`); рисунок клина, асфальт и
//! тротуар от сечения шва к своим полуширинам, — игра (`roads/taper_mesh.rs`).
//!
//! Только картинка: `RoadLine` не меняется, навмеш и разбор видят ширину
//! участка как есть. Машины — тоже, но ряд у бордюра на длину клина
//! прерывается (`row_breaks`, `roads/pockets.rs` игры): иначе он встал бы на
//! тротуар.

mod seams;

use glam::Vec2;

use crate::along::cut;
use crate::model::polyline_length;

/// Длина клина на метр разницы ширин по умолчанию, м: полоса в 3.3 м
/// появляется за 33 м — как отгон уширения на городской улице. В игре — ручка
/// `Taper` ([`RoadShape::taper`](crate::model::RoadShape::taper)); здесь — для тестов,
/// и число берётся у формы по умолчанию, чтобы два места не разъехались.
#[cfg(any(test, feature = "test-support"))]
pub const TAPER_PER_METER: f32 = crate::model::RoadShape::DEFAULT.taper;
/// Самый короткий клин, м: короче — та же ступенька, только скошенная.
const TAPER_MIN_LENGTH: f32 = 1.0;
/// Доля нарисованной длины way, которую может занять один клин: у way бывают
/// клинья с обоих концов, и между ними должна остаться полная ширина. Ею же
/// ограничен разрыв ряда машин на клине (`pockets::row_breaks` игры).
pub const TAPER_MAX_SHARE: f32 = 0.45;

/// Клин у одного торца way: длина по разнице ширин (до обрезки по длине
/// нарисованного пути), дорога, с чьего сечения он начинается у шва
/// (`seam`), и стороны `[слева, справа]` по ходу точек way, которые он ведёт
/// от сечения шва к своим полуширинам (хотя бы одна). Сечение у шва двояко:
/// у сужающего клина оно у узкого соседа — широкая дорога сужается к шву; у
/// встречного — у широкого соседа: дорога растёт к узлу до его ширины.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Taper {
    pub length: f32,
    pub seam: usize,
    pub sides: [bool; 2],
}

impl Taper {
    /// Кромка, которую клин не трогает: `+1` — левая по ходу way, `-1` —
    /// правая, `None` — клин симметричен. Раскладка полос на односторонне
    /// суженном клине прижата к ней (`roads/paint.rs` игры).
    pub fn kept(&self) -> Option<f32> {
        match self.sides {
            [true, true] => None,
            [false, _] => Some(1.0),
            [true, false] => Some(-1.0),
        }
    }
}

/// Клинья карты: у каждой дороги — по торцам `[начало, конец]`. Находит их
/// [`Tapers::new`] — поиск по швам (`tapers/seams.rs`).
#[derive(Debug, Default)]
pub struct Tapers {
    ends: Vec<[Option<Taper>; 2]>,
    pub count: usize,
}

impl Tapers {
    /// Клинья у торцов дороги `[начало, конец]`.
    pub fn at(&self, road: usize) -> [Option<Taper>; 2] {
        self.ends.get(road).copied().unwrap_or([None; 2])
    }

    /// Клин теста у торца `end` дороги `road`, как если бы его нашёл [`Self::new`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn set(&mut self, road: usize, end: usize, taper: Taper) {
        if self.ends[road][end].is_none() {
            self.count += 1;
        }
        self.ends[road][end] = Some(taper);
    }
}

/// Нарисованный путь, разрезанный под клинья: `(клин у начала, середина, клин
/// у конца)`. Оба клина смотрят **от узла шва** — от сечения шва к своим
/// полуширинам (у сужающего клина сечение шва уже своего, у встречного —
/// шире).
/// Длина клина обрезается до [`TAPER_MAX_SHARE`] пути; клин короче
/// [`TAPER_MIN_LENGTH`] не кладётся, и его конец остаётся в середине.
pub fn split(path: &[Vec2], lengths: [Option<f32>; 2]) -> [Option<Vec<Vec2>>; 3] {
    let total = polyline_length(path);
    let [head, tail] = fit(total, lengths);
    let from = head.unwrap_or(0.0);
    let to = total - tail.unwrap_or(0.0);
    let head_path = head.map(|length| {
        let mut piece = cut(path, 0.0, length);
        piece.dedup();
        piece
    });
    let tail_path = tail.map(|length| {
        let mut piece = cut(path, total - length, total);
        piece.reverse();
        piece.dedup();
        piece
    });
    [head_path, Some(cut(path, from, to)), tail_path]
}

/// Длины клиньев `[у начала, у конца]` на пути длиной `total` — так, как их
/// нарежет [`split`]: не больше [`TAPER_MAX_SHARE`] пути, короче
/// [`TAPER_MIN_LENGTH`] — клина нет. Слой краски (`roads/paint.rs` игры) плывёт по
/// тем же длинам.
pub fn fit(total: f32, lengths: [Option<f32>; 2]) -> [Option<f32>; 2] {
    lengths.map(|length| {
        length
            .map(|length| length.min(total * TAPER_MAX_SHARE))
            .filter(|&length| length >= TAPER_MIN_LENGTH)
    })
}

/// Клинья улицы: пары «срезанный путь, клин, торец» из головного и хвостового
/// клиньев, у кого они есть
pub fn wedge_run<'a>(
    head: &'a Option<Vec<Vec2>>,
    tail: &'a Option<Vec<Vec2>>,
    ends: [Option<Taper>; 2],
) -> Vec<(&'a [Vec2], Taper, bool)> {
    [(head, ends[0], false), (tail, ends[1], true)]
        .into_iter()
        .filter_map(|(path, taper, end)| Some((path.as_deref()?, taper?, end)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_hands_out_both_tapers_from_the_seam_inwards() {
        let path = [Vec2::ZERO, Vec2::new(100.0, 0.0)];
        let [head, middle, tail] = split(&path, [Some(20.0), Some(30.0)]);
        assert_eq!(head.unwrap(), vec![Vec2::ZERO, Vec2::new(20.0, 0.0)]);
        assert_eq!(
            middle.unwrap(),
            vec![Vec2::new(20.0, 0.0), Vec2::new(70.0, 0.0)]
        );
        assert_eq!(
            tail.unwrap(),
            vec![Vec2::new(100.0, 0.0), Vec2::new(70.0, 0.0)]
        );
    }

    #[test]
    fn a_taper_never_takes_more_than_its_share_of_a_short_way() {
        let path = [Vec2::ZERO, Vec2::new(40.0, 0.0), Vec2::new(40.0, 20.0)];
        let [head, _, tail] = split(&path, [Some(66.0), None]);
        assert!(tail.is_none());
        let head = head.unwrap();
        let length = polyline_length(&head);
        assert!((length - 60.0 * TAPER_MAX_SHARE).abs() < 1e-3, "{length}");
    }

    /// Подогнанная длина клина — либо `None`, либо не меньше
    /// `TAPER_MIN_LENGTH`: на неё делится доля вдоль клина
    /// (`network::pairs::align::seam_blend`, `facing_half`), нулевая длина
    /// дала бы там `0/0`.
    #[test]
    fn a_fitted_taper_is_never_shorter_than_the_minimum() {
        let lengths = [
            [None, Some(0.0)],
            [Some(0.999), None],
            [Some(1.0), Some(50.0)],
            [Some(f32::NAN), None],
        ];
        for total in [0.0, 1.0, 2.0, 10.0, 1000.0] {
            for pair in lengths {
                for length in fit(total, pair).into_iter().flatten() {
                    assert!(length.is_finite() && length >= TAPER_MIN_LENGTH, "{total} {length}");
                }
            }
        }
    }
}
