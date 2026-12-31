use std::process::Command;

fn run(frames: usize, keys: &str) -> String {
    run_with(frames, keys, &[])
}
fn run_with(frames: usize, keys: &str, options: &[&str]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_shadowjog"));
    cmd.arg("--headless")
        .arg(format!("--frames={frames}"))
        .args(options);
    if !keys.is_empty() {
        cmd.arg(format!("--input={keys}"));
    }
    let output = cmd.output().unwrap();
    let log = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{log}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let peak: u16 = log
        .split("peak ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(peak > 1000, "missing DSP output: {log}");
    let visible: usize = log
        .split("frames, ")
        .last()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(visible > frames / 2, "blank display: {log}");
    log
}
#[test]
#[ignore = "needs ROM assets"]
fn skip_options_and_new_game() {
    let log = run(
        2250,
        "700:Start,900:Select,930:Start,1000:Down,1030:Start,1100:Up,1150:B,1200:Start,1250:Down,1300:B,1350:Down,1400:Start,1450:Start,1500:Start,1550:Down,1575:Down,1600:B,1700:Start",
    );
    for expected in [
        "716 Title",
        "Saves row 2",
        "Main row 2",
        "Options row 0",
        "controls: 1",
        "stereo: 0",
        "music: 1",
        "music: 0",
        "music: 3",
        "Engine New",
        "LoadScene $0003",
    ] {
        assert!(log.contains(expected), "missing {expected} in {log}");
    }
    assert!(!log.contains("Skyline"));
}
#[test]
#[ignore = "needs ROM assets"]
fn film_and_title_use_only_high_level_rust() {
    let log = run(3850, "");
    for stage in [
        "475 Crawl",
        "1510 Skyline",
        "2725 Building",
        "3542 Title",
        "3662 Main row 0",
    ] {
        assert!(log.contains(stage), "{log}");
    }
}
#[test]
#[ignore = "needs ROM assets"]
fn idle_branch_and_second_timeout() {
    let log = run(8400, "");
    assert!(log.contains("LoadScene $00AB"), "{log}");
    assert_eq!(log.matches(" Title").count(), 2, "{log}");
    assert_eq!(log.matches(" Crawl").count(), 2, "{log}");
}
#[test]
#[ignore = "needs ROM assets"]
fn pan_and_blend_both_accept_skip() {
    for f in [2100, 3100] {
        let log = run(f + 200, &format!("{f}:B"));
        assert!(log.contains(&format!("{} Title", f + 16)), "{log}");
    }
}

#[test]
#[ignore = "needs ROM assets"]
fn matchbox_and_party_status() {
    let log = run(
        5000,
        "700:Start,1000:Start,3900:Start,4080:Down,4110:B,4180:Down,4210:B,4410:B,4560:Select,4700:Select,4840:B",
    );
    for step in [
        "Character Items",
        "Use object $08CE",
        "Character menu closed",
        "Party status",
    ] {
        assert!(log.contains(step), "{log}")
    }
}

#[test]
#[ignore = "needs ROM assets"]
fn button_chord_restarts_the_console() {
    let log = run(
        3300,
        "700:Start,1000:Start,2200:L,2200:R,2200:Start,2200:Select,2900:Start",
    );
    assert!(log.contains("Soft reset"), "{log}");
    assert_eq!(log.matches(" Copyright").count(), 2, "{log}");
    assert_eq!(log.matches(" Title").count(), 2, "{log}");
}

/// Presses with a pause between them. A
/// dash is a pause without one.
fn presses(start: usize, keys: &str) -> String {
    let events = keys.split_whitespace().enumerate();
    let events: Vec<_> = events
        .filter(|(_, key)| *key != "-")
        .map(|(i, key)| format!("{}:{key}", start + 40 * i))
        .collect();
    format!("700:Start,1000:Start,{}", events.join(","))
}
#[test]
#[ignore = "needs ROM assets"]
fn learn_all_keywords_twice() {
    let debug = presses(3400, "Debug Down Down Down Down Down B B - - B - - Debug");
    // Use the Matchbox test conversation and page through Ask to Volcano.
    let log = run_with(
        6350,
        &format!(
            "{debug},4100:Start,4280:Down,4310:B,4380:Down,4410:B,5000:Down,5060:Down,5100:B,\
                  5250:R,5350:R,5450:R,5550:R,5650:R,5750:R,5850:R,6020:B"
        ),
        &["--mods=tests/mods/conversation"],
    );
    assert_eq!(
        log.matches("Debug: All keywords learned").count(),
        2,
        "{log}"
    );
    assert!(log.contains("Debug menu closed"), "{log}");
    assert!(log.contains("Conversation 5000 topic 3F"), "{log}");
}
#[test]
#[ignore = "needs ROM assets"]
fn debug_menu_changes_the_game() {
    // Money, a runner, all items, a saved game and the way back to it.
    let log = run(
        5200,
        &presses(
            3400,
            "Debug Down Down Down B Down B Up Up B B Select Down B B Select \
             Up Up Up Up Up Up B Down B",
        ),
    );
    for step in [
        "Debug menu",
        "Debug: Nuyen: 10000",
        "Debug: Hired Spatter",
        "Debug: Items carried: 75",
        "Debug: Point remembered",
        "Debug: Warp to $003",
    ] {
        assert!(log.contains(step), "missing {step} in {log}");
    }
    assert_eq!(log.matches("LoadScene $0003").count(), 2, "{log}");
}
#[test]
#[ignore = "needs ROM assets"]
fn debug_menu_saves_loads_and_warps() {
    let log = run(
        5000,
        &presses(
            3400,
            "Debug Up Up Up Up B Up B Down B Down B Select Down B \
             - - - - - - - - - - Debug Down B Left Up Start",
        ),
    );
    for step in [
        "Debug: Slot 1 is empty",
        "Saved slot 1",
        "Debug: Loaded slot 1",
        "LoadScene $0013",
    ] {
        assert!(log.contains(step), "missing {step} in {log}");
    }
}
#[test]
#[ignore = "needs ROM assets"]
fn debug_key_waits_for_a_player() {
    let log = run(2000, "700:Start,1000:Start,1300:Debug,1500:Debug");
    assert_eq!(log.matches("No debug menu").count(), 2, "{log}");
}
#[test]
#[ignore = "needs ROM assets"]
fn settings_stop_the_game_and_change_it() {
    // On the title, where the game itself has no such menu. The first press of
    // Start in the menu must not start the game.
    let log = run(
        4300,
        "700:Start,900:Settings,905:Down,910:Down,915:B,920:Start,930:Select,940:Settings,\
         1000:Start,4000:Start,4050:Settings,4055:Down,4060:Down,4065:B,4070:B,4090:Select,4100:Select",
    );
    for step in [
        "900 Settings menu",
        "915 Enhancements menu",
        "920 Instant text: true",
        "4070 Instant text: false",
    ] {
        assert!(log.contains(step), "missing {step} in {log}");
    }
    assert_eq!(log.matches("Engine New").count(), 1, "{log}");
    let frame = |text: &str| -> usize {
        let line = log.lines().find(|l| l.contains(text)).unwrap();
        line.split_whitespace().next().unwrap().parse().unwrap()
    };
    assert!(frame("Engine New") > 1000, "{log}");
    // The character menu used to take 70 frames.
    assert!(frame("Character menu") < 4010, "{log}")
}

#[test]
#[ignore = "needs ROM assets"]
fn title_port_options() {
    let log = run(
        2000,
        "700:Start,900:Up,940:Start,970:Up,1000:Up,1040:Start,1060:Down,1080:Down,1090:B,\
         1100:B,1120:Down,1130:B,1140:Down,1150:B,1160:Select,1165:Down,1170:B,1175:Down,1180:B,1190:Select,\
         1200:Down,1220:Down,1225:Down,1230:Down,1240:Start,1280:Select,\
         1320:Down,1340:B,1380:Select,1390:Down,1395:Down,1400:B,1410:Select,1420:Select,\
         1460:Down,1500:Start,1540:Start",
    );
    for step in [
        "Options row 3",
        "1040 Settings menu",
        "1090 Enhancements menu",
        "1100 Instant text: true",
        "1130 New topics: true",
        "1150 Quick items: true",
        "1170 Bug fixes menu",
        "1180 Firearms caps at 9: true",
        "1240 Gamepad bindings menu",
        "1340 Keyboard bindings menu",
        "1400 Mouse bindings menu",
        "Options row 4",
        "Engine New",
    ] {
        assert!(log.contains(step), "missing {step} in {log}");
    }
    assert_eq!(log.matches("Engine New").count(), 1);
}

#[test]
#[ignore = "needs ROM assets"]
fn scripts_reload_with_a_key() {
    let log = run(4600, "700:Start,1000:Start,1300:Reload,3900:Reload");
    assert_eq!(
        log.matches("No reload without a player").count(),
        1,
        "{log}"
    );
    assert_eq!(log.matches("Reloaded 936 Lua scripts").count(), 1, "{log}");
    assert_eq!(log.matches("LoadScene $0003").count(), 2, "{log}");
}

#[test]
#[ignore = "needs ROM assets"]
fn conversation_of_a_mod() {
    let log = run_with(
        5600,
        "700:Start,1000:Start,3900:Start,4080:Down,4110:B,4180:Down,4210:B,4410:B,4800:Down,4860:B,5300:Down,5400:B",
        &["--mods=tests/mods/conversation"],
    );
    assert!(log.contains("Conversation 5000 topic FF"), "{log}");
    assert!(log.contains("Conversation 5000 topic FE"), "{log}");
}
