//! Regressions from whole-game traces that advanced past the recorded combat RNG cursor.
use pac_sim::{
    core::{
        board::effect_in_orientation,
        pokemon_entity::{Eid, Team},
    },
    enums::{Orientation, Pkm, Synergy, pkm_index},
    game::Game,
    models::{pokemon_factory::create_pokemon_from_name, synergies::compute_synergies},
};

#[test]
fn spiky_shield_follows_caster_when_retaliation_moves_it_mid_row() {
    let mut game = Game::blank(0, None);
    let sim = &mut game.world;
    let model = create_pokemon_from_name(sim, Pkm::QUILLADIN);
    let caster = Eid::new_entity(sim, model, 2, 1, Team::BLUE_TEAM);
    let mut visited = vec![];
    effect_in_orientation(sim, caster, Err(Orientation::RIGHT), None, |sim, cell| {
        visited.push((cell.x, cell.y));
        if cell.x == 3 {
            sim[caster].position_x = 7;
            sim[caster].position_y = 2;
        }
    });
    assert_eq!(visited, [(3, 1), (4, 2), (5, 2), (6, 2), (7, 2)]);
}

#[test]
fn arceus_form_tracks_the_first_active_synergy() {
    let mut game = Game::blank(0, None);
    let sim = &mut game.world;
    let id = create_pokemon_from_name(sim, Pkm::ARCEUS);
    sim[id].position_y = 1;
    for (synergy, form) in [
        (Synergy::WILD, Pkm::ARCEUS_FIGHTING),
        (Synergy::ARTIFICIAL, Pkm::ARCEUS_STEEL),
    ] {
        compute_synergies(sim, &[id], &[(synergy, 4.)]);
        assert_eq!(Some(sim[id].index), pkm_index(form));
    }
}
