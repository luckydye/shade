/// The presets bundled with every build, as `(name, preset JSON)`.
pub const BUNDLED_PRESETS: &[(&str, &str)] = &[
    (
        "Clean Warm",
        include_str!("../../../shade-web/src/ui/bundled-presets/clean-warm.json"),
    ),
    (
        "Film",
        include_str!("../../../shade-web/src/ui/bundled-presets/film.json"),
    ),
];

pub fn bundled_preset_json(name: &str) -> Option<&'static str> {
    BUNDLED_PRESETS
        .iter()
        .find(|(preset_name, _)| *preset_name == name)
        .map(|(_, json)| *json)
}
