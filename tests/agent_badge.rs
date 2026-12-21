//! Метка агентского запуска в витрине — `QWE_AGENT=1` в строке запуска.
//!
//! Инвентарь флагов (`flags::tests`) держит перечень в доках равным таблице, но
//! не видит, подключена ли строка к чему-нибудь: имя может стоять и там, и там,
//! а витрина метку не получать. Здесь закреплена сама проводка: переменная
//! запуска в окружении — витрине ставится ресурс `AgentBrpSession`, без неё —
//! нет.
//!
//! Переключатель читает окружение один раз за процесс, так что каждый случай —
//! свой процесс: тест перезапускает свой бинарник с готовым окружением, и
//! дочерний прогон уже проверяет витрину — [`AgentBadgePlugin`] без остальных
//! плагинов: метка ставится ещё в `build`.

use std::process::Command;

use bevy::prelude::*;

use qwe::ui::{AgentBadgePlugin, AgentBrpSession};

/// Случай дочернего прогона: `badge` — в окружении стоит `QWE_AGENT`, `none` —
/// ни одной переменной запуска.
const CASE: &str = "AGENT_BADGE_TEST_CASE";

const TEST: &str = "a_demo_gets_the_badge_only_under_the_launch_variables";

#[test]
fn a_demo_gets_the_badge_only_under_the_launch_variables() {
    if let Ok(case) = std::env::var(CASE) {
        let mut app = App::new();
        app.add_plugins(AgentBadgePlugin);
        assert_eq!(
            app.world().contains_resource::<AgentBrpSession>(),
            case == "badge",
            "case {case}"
        );
        return;
    }

    for case in ["badge", "none"] {
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", TEST])
            .env(CASE, case)
            .env_remove("BRP_PORT")
            .env_remove("QWE_AGENT");
        if case == "badge" {
            child.env("QWE_AGENT", "1");
        }
        let status = child.status().unwrap();
        assert!(status.success(), "case {case}");
    }
}
