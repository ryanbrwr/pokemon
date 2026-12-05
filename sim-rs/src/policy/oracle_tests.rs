//! Drive captured TypeScript preparation fixtures through the same native command entry points.
use crate::{
    enums::*,
    game::{
        Game,
        enums::{GamePhaseState, Role},
        models::player::update_synergies,
        pokemon::factory::{Custom, create_pokemon_from_name},
        room, shop,
    },
    js::Rng,
    policy::{Plan, Policy, play_prep},
};
use serde_json::{Value, json};
#[test]
fn capture_preparations() {
    let fixtures: Vec<Value> = if let Some(path) = std::env::var_os("PAC_PREP_ORACLE") {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    } else {
        serde_json::from_str(FIXTURES).unwrap()
    };
    let mut failures = vec![];
    for f in fixtures {
        let n = f["n"].as_i64().unwrap() as i32;
        let mut g = Game::blank(n + 47, None);
        g.state.phase = GamePhaseState::PICK;
        g.state.light_x = 3.;
        g.state.light_y = 2.;
        g.state.stage_level = f["stage"].as_f64().unwrap();
        g.state.shop = shop::new_shop(&mut g);
        let s = room::new_player(
            &mut g,
            "player",
            "player",
            0.,
            0.,
            "0129/Normal",
            false,
            1.,
            "",
            Role::BASIC,
        );
        for u in f["initial"].as_array().unwrap() {
            let id = create_pokemon_from_name(
                &mut g,
                Pkm::parse(u["name"].as_str().unwrap()).unwrap(),
                Custom::None,
            );
            let p = &mut g.world[id];
            p.id = u["id"].as_str().unwrap().into();
            p.position_x = u["x"].as_i64().unwrap() as i32;
            p.position_y = u["y"].as_i64().unwrap() as i32;
            g.world.players[s].board.set(id, ());
        }
        g.state.players[s].board_size = if g.state.stage_level < 8. { 2. } else { 4. };
        update_synergies(&mut g, s);
        g.state.players[s].shop = f["shop"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| Pkm::parse(v.as_str()?))
            .collect();
        g.world.players[s].items.extend(
            f["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|v| Item::parse(v.as_str()?)),
        );
        g.world.players[s].money = f["money"].as_f64().unwrap();
        g.world.players[s].life = f["life"].as_f64().unwrap();
        g.world.players[s].level = f["level"].as_f64().unwrap();
        g.world.uuid_counter = 1000;
        g.world.rng = Rng::new(23700 + n);
        let p = if f.get("policy").is_some() {
            Policy::from_value(&f["policy"]).unwrap()
        } else {
            Policy::from_value(
                &serde_json::from_str(if n % 2 == 1 {
                    include_str!("../../../full-match/benchmark/craft-v6.json")
                } else {
                    include_str!("../../../full-match/benchmark/craft-v5.json")
                })
                .unwrap(),
            )
            .unwrap()
        };
        let mut plan: Plan = serde_json::from_value(f["plan"].clone()).unwrap();
        play_prep(&mut g, s, &mut plan, &p).unwrap();
        let player = &g.world.players[s];
        let board:Vec<_>=player.board.keys().into_iter().map(|id|{let u=&g.world[id];json!({"name":u.name.as_str(),"id":u.id,"x":u.position_x,"y":u.position_y,"items":u.items.values().iter().map(|i|i.as_str()).collect::<Vec<_>>(),"stars":u.stars as i64})}).collect();
        let actual = json!({"board":board,"shop":g.state.players[s].shop.iter().map(|v|v.as_str()).collect::<Vec<_>>(),"items":player.items.iter().map(|v|v.as_str()).collect::<Vec<_>>(),"money":player.money as i64,"level":player.level as i64,"xp":g.state.players[s].experience_manager.experience as i64,"rng":g.world.rng.calls,"uuid":g.world.uuid_counter});
        if actual != f["expected"] {
            failures.push(json!({"n":n,"expected":f["expected"],"actual":actual}))
        }
    }

    if let Some(path) = std::env::var_os("PAC_PREP_DIFF") {
        std::fs::write(path, serde_json::to_vec(&failures).unwrap()).unwrap()
    }
    assert_eq!(failures.len(), 0, "preparation snapshots differ");
}

// Captured with the upstream TrainingRoom commands and playPrep for both published policies
// (sim-rs/game-parity/prep/oracle.ts, v7 upstream f3dd93df).
const FIXTURES: &str = r#"[{"n":0,"stage":3,"life":100,"money":8,"level":2,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":0,"id":"u00008"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"SQUIRTLE","id":"u00006","x":3,"y":1,"items":[],"stars":1},{"name":"CHARMANDER","id":"u00007","x":2,"y":0,"items":[],"stars":1},{"name":"BULBASAUR","id":"u00008","x":4,"y":3,"items":[],"stars":1},{"name":"CLEFAIRY","id":"u01013","x":3,"y":3,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2},{"name":"SQUIRTLE","id":"u01014","x":1,"y":0,"items":[],"stars":1},{"name":"CHARMANDER","id":"u01015","x":3,"y":0,"items":[],"stars":1}],"shop":["DEFAULT","DEFAULT","DEFAULT","MAGIKARP","GEODUDE","ABRA"],"items":[],"money":0,"level":3,"xp":2,"rng":0,"uuid":1016}},{"n":1,"stage":8,"life":53,"money":22,"level":4,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":3,"id":"u00008"},{"name":"PIDGEY","x":3,"y":1,"id":"u00009"},{"name":"GEODUDE","x":4,"y":0,"id":"u00010"},{"name":"RATTATA","x":5,"y":0,"id":"u00011"},{"name":"ABRA","x":6,"y":0,"id":"u00012"},{"name":"SQUIRTLE","x":7,"y":0,"id":"u00013"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"CHARMANDER","id":"u00007","x":2,"y":3,"items":[],"stars":1},{"name":"BULBASAUR","id":"u00008","x":3,"y":3,"items":[],"stars":1},{"name":"PIDGEY","id":"u00009","x":5,"y":0,"items":[],"stars":1},{"name":"GEODUDE","id":"u00010","x":4,"y":0,"items":[],"stars":1},{"name":"RATTATA","id":"u00011","x":4,"y":3,"items":[],"stars":1},{"name":"ABRA","id":"u00012","x":4,"y":1,"items":[],"stars":1},{"name":"WARTORTLE","id":"u01008","x":3,"y":1,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2}],"shop":["DEFAULT","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":[],"money":9,"level":5,"xp":2,"rng":0,"uuid":1015}},{"n":2,"stage":11,"life":100,"money":48,"level":4,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":3,"id":"u00008"},{"name":"PIDGEY","x":3,"y":1,"id":"u00009"},{"name":"GEODUDE","x":4,"y":0,"id":"u00010"},{"name":"RATTATA","x":5,"y":0,"id":"u00011"},{"name":"ABRA","x":6,"y":0,"id":"u00012"},{"name":"SQUIRTLE","x":7,"y":0,"id":"u00013"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"CHARMANDER","id":"u00007","x":4,"y":3,"items":[],"stars":1},{"name":"BULBASAUR","id":"u00008","x":3,"y":3,"items":[],"stars":1},{"name":"PIDGEY","id":"u00009","x":2,"y":1,"items":[],"stars":1},{"name":"GEODUDE","id":"u00010","x":4,"y":0,"items":[],"stars":1},{"name":"RATTATA","id":"u00011","x":5,"y":0,"items":[],"stars":1},{"name":"ABRA","id":"u00012","x":4,"y":1,"items":[],"stars":1},{"name":"WARTORTLE","id":"u01008","x":3,"y":1,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2}],"shop":["DEFAULT","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":[],"money":35,"level":5,"xp":2,"rng":0,"uuid":1014}},{"n":3,"stage":16,"life":53,"money":39,"level":7,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":3,"id":"u00008"},{"name":"PIDGEY","x":3,"y":1,"id":"u00009"},{"name":"GEODUDE","x":4,"y":0,"id":"u00010"},{"name":"RATTATA","x":5,"y":0,"id":"u00011"},{"name":"ABRA","x":6,"y":0,"id":"u00012"},{"name":"SQUIRTLE","x":7,"y":0,"id":"u00013"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"BULBASAUR","id":"u00008","x":4,"y":3,"items":[],"stars":1},{"name":"PIDGEY","id":"u00009","x":6,"y":0,"items":[],"stars":1},{"name":"GEODUDE","id":"u00010","x":4,"y":0,"items":[],"stars":1},{"name":"RATTATA","id":"u00011","x":1,"y":3,"items":[],"stars":1},{"name":"WARTORTLE","id":"u01008","x":4,"y":1,"items":[],"stars":2},{"name":"GEODUDE","id":"u01017","x":2,"y":0,"items":[],"stars":1},{"name":"CHARMELEON","id":"u01026","x":3,"y":3,"items":[],"stars":2},{"name":"DRATINI","id":"u01034","x":2,"y":3,"items":[],"stars":1},{"name":"KADABRA","id":"u01042","x":3,"y":1,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2},{"name":"TORCHIC","id":"u01044","x":5,"y":3,"items":[],"stars":1}],"shop":["OSHAWOTT","RALTS","NACLI","SNIVY","KLINK","HATENNA"],"items":[],"money":15,"level":7,"xp":0,"rng":126,"uuid":1069}},{"n":4,"stage":21,"life":100,"money":46,"level":7,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":3,"id":"u00008"},{"name":"PIDGEY","x":3,"y":1,"id":"u00009"},{"name":"GEODUDE","x":4,"y":0,"id":"u00010"},{"name":"RATTATA","x":5,"y":0,"id":"u00011"},{"name":"ABRA","x":6,"y":0,"id":"u00012"},{"name":"SQUIRTLE","x":7,"y":0,"id":"u00013"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"CHARMANDER","id":"u00007","x":4,"y":0,"items":[],"stars":1},{"name":"PIDGEY","id":"u00009","x":1,"y":0,"items":[],"stars":1},{"name":"WARTORTLE","id":"u01008","x":4,"y":1,"items":[],"stars":2},{"name":"CLEFAIRY","id":"u01015","x":3,"y":3,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2},{"name":"CHARMANDER","id":"u01017","x":2,"y":0,"items":[],"stars":1},{"name":"OSHAWOTT","id":"u01042","x":1,"y":3,"items":[],"stars":1},{"name":"IVYSAUR","id":"u01088","x":4,"y":3,"items":[],"stars":2},{"name":"KADABRA","id":"u01113","x":3,"y":1,"items":[],"stars":2},{"name":"IVYSAUR","id":"u01156","x":2,"y":3,"items":[],"stars":2},{"name":"LITTEN","id":"u01158","x":5,"y":3,"items":[],"stars":1}],"shop":["BELDUM","DEFAULT","HONEDGE","MAGNEMITE","MAGNEMITE","DEFAULT"],"items":[],"money":7,"level":7,"xp":0,"rng":144,"uuid":1160}},{"n":5,"stage":25,"life":53,"money":33,"level":7,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":3,"id":"u00008"},{"name":"PIDGEY","x":3,"y":1,"id":"u00009"},{"name":"GEODUDE","x":4,"y":0,"id":"u00010"},{"name":"RATTATA","x":5,"y":0,"id":"u00011"},{"name":"ABRA","x":6,"y":0,"id":"u00012"},{"name":"SQUIRTLE","x":7,"y":0,"id":"u00013"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"CHARMANDER","id":"u00007","x":0,"y":0,"items":[],"stars":1},{"name":"BULBASAUR","id":"u00008","x":4,"y":3,"items":[],"stars":1},{"name":"PIDGEY","id":"u00009","x":3,"y":0,"items":[],"stars":1},{"name":"ABRA","id":"u00012","x":4,"y":1,"items":[],"stars":1},{"name":"WARTORTLE","id":"u01008","x":3,"y":1,"items":[],"stars":2},{"name":"ABRA","id":"u01015","x":2,"y":1,"items":[],"stars":1},{"name":"CHARMANDER","id":"u01016","x":1,"y":0,"items":[],"stars":1},{"name":"BULBASAUR","id":"u01079","x":2,"y":3,"items":[],"stars":1},{"name":"DRAGONAIR","id":"u01140","x":3,"y":3,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2},{"name":"QUAXLY","id":"u01142","x":5,"y":3,"items":[],"stars":1}],"shop":["DEFAULT","PIPLUP","ARON","MAGBY","DEFAULT","BOUNSWEET"],"items":[],"money":5,"level":7,"xp":0,"rng":144,"uuid":1144}},{"n":6,"stage":3,"life":100,"money":8,"level":2,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":0,"id":"u00008"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"SQUIRTLE","id":"u00006","x":3,"y":1,"items":[],"stars":1},{"name":"CHARMANDER","id":"u00007","x":2,"y":0,"items":[],"stars":1},{"name":"BULBASAUR","id":"u00008","x":4,"y":3,"items":[],"stars":1},{"name":"CLEFAIRY","id":"u01013","x":3,"y":3,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2},{"name":"SQUIRTLE","id":"u01014","x":1,"y":0,"items":[],"stars":1},{"name":"CHARMANDER","id":"u01015","x":3,"y":0,"items":[],"stars":1}],"shop":["DEFAULT","DEFAULT","DEFAULT","MAGIKARP","GEODUDE","ABRA"],"items":[],"money":0,"level":3,"xp":2,"rng":0,"uuid":1016}},{"n":7,"stage":8,"life":53,"money":22,"level":4,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":3,"id":"u00008"},{"name":"PIDGEY","x":3,"y":1,"id":"u00009"},{"name":"GEODUDE","x":4,"y":0,"id":"u00010"},{"name":"RATTATA","x":5,"y":0,"id":"u00011"},{"name":"ABRA","x":6,"y":0,"id":"u00012"},{"name":"SQUIRTLE","x":7,"y":0,"id":"u00013"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"CHARMANDER","id":"u00007","x":2,"y":3,"items":[],"stars":1},{"name":"BULBASAUR","id":"u00008","x":3,"y":3,"items":[],"stars":1},{"name":"PIDGEY","id":"u00009","x":5,"y":0,"items":[],"stars":1},{"name":"GEODUDE","id":"u00010","x":4,"y":0,"items":[],"stars":1},{"name":"RATTATA","id":"u00011","x":4,"y":3,"items":[],"stars":1},{"name":"ABRA","id":"u00012","x":4,"y":1,"items":[],"stars":1},{"name":"WARTORTLE","id":"u01008","x":3,"y":1,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2}],"shop":["DEFAULT","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":[],"money":9,"level":5,"xp":2,"rng":0,"uuid":1015}},{"n":8,"stage":11,"life":100,"money":48,"level":4,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":3,"id":"u00008"},{"name":"PIDGEY","x":3,"y":1,"id":"u00009"},{"name":"GEODUDE","x":4,"y":0,"id":"u00010"},{"name":"RATTATA","x":5,"y":0,"id":"u00011"},{"name":"ABRA","x":6,"y":0,"id":"u00012"},{"name":"SQUIRTLE","x":7,"y":0,"id":"u00013"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"CHARMANDER","id":"u00007","x":4,"y":3,"items":[],"stars":1},{"name":"BULBASAUR","id":"u00008","x":3,"y":3,"items":[],"stars":1},{"name":"PIDGEY","id":"u00009","x":2,"y":1,"items":[],"stars":1},{"name":"GEODUDE","id":"u00010","x":4,"y":0,"items":[],"stars":1},{"name":"RATTATA","id":"u00011","x":5,"y":0,"items":[],"stars":1},{"name":"ABRA","id":"u00012","x":4,"y":1,"items":[],"stars":1},{"name":"WARTORTLE","id":"u01008","x":3,"y":1,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2}],"shop":["DEFAULT","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":[],"money":35,"level":5,"xp":2,"rng":0,"uuid":1014}},{"n":9,"stage":16,"life":53,"money":39,"level":7,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":3,"id":"u00008"},{"name":"PIDGEY","x":3,"y":1,"id":"u00009"},{"name":"GEODUDE","x":4,"y":0,"id":"u00010"},{"name":"RATTATA","x":5,"y":0,"id":"u00011"},{"name":"ABRA","x":6,"y":0,"id":"u00012"},{"name":"SQUIRTLE","x":7,"y":0,"id":"u00013"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"PIDGEY","id":"u00009","x":6,"y":0,"items":[],"stars":1},{"name":"ABRA","id":"u00012","x":5,"y":1,"items":[],"stars":1},{"name":"WARTORTLE","id":"u01008","x":3,"y":1,"items":[],"stars":2},{"name":"ABRA","id":"u01015","x":0,"y":0,"items":[],"stars":1},{"name":"MAGBY","id":"u01031","x":4,"y":1,"items":[],"stars":1},{"name":"MAGBY","id":"u01076","x":2,"y":1,"items":[],"stars":1},{"name":"IVYSAUR","id":"u01101","x":3,"y":3,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2},{"name":"CHARMELEON","id":"u01104","x":4,"y":3,"items":[],"stars":2},{"name":"DRATINI","id":"u01106","x":2,"y":3,"items":[],"stars":1}],"shop":["LILLIPUP","GOOMY","DEFAULT","DEFAULT","DEFAULT","CYNDAQUIL"],"items":["TM_RAGE"],"money":13,"level":7,"xp":0,"rng":108,"uuid":1107}},{"n":10,"stage":21,"life":100,"money":46,"level":7,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":3,"id":"u00008"},{"name":"PIDGEY","x":3,"y":1,"id":"u00009"},{"name":"GEODUDE","x":4,"y":0,"id":"u00010"},{"name":"RATTATA","x":5,"y":0,"id":"u00011"},{"name":"ABRA","x":6,"y":0,"id":"u00012"},{"name":"SQUIRTLE","x":7,"y":0,"id":"u00013"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"CHARMANDER","id":"u00007","x":4,"y":0,"items":[],"stars":1},{"name":"BULBASAUR","id":"u00008","x":6,"y":3,"items":[],"stars":1},{"name":"PIDGEY","id":"u00009","x":1,"y":0,"items":[],"stars":1},{"name":"WARTORTLE","id":"u01008","x":3,"y":1,"items":[],"stars":2},{"name":"CLEFAIRY","id":"u01015","x":3,"y":3,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2},{"name":"CHARMANDER","id":"u01017","x":2,"y":0,"items":[],"stars":1},{"name":"OSHAWOTT","id":"u01033","x":5,"y":3,"items":[],"stars":1},{"name":"OSHAWOTT","id":"u01150","x":1,"y":3,"items":[],"stars":1},{"name":"BULBASAUR","id":"u01159","x":3,"y":0,"items":[],"stars":1},{"name":"LITTEN","id":"u01222","x":4,"y":3,"items":[],"stars":1},{"name":"LITTEN","id":"u01288","x":2,"y":3,"items":[],"stars":1}],"shop":["ABRA","CYNDAQUIL","CATERPIE","ARON","DEFAULT","FUECOCO"],"items":[],"money":7,"level":7,"xp":0,"rng":378,"uuid":1291}},{"n":11,"stage":25,"life":53,"money":33,"level":7,"shop":["SQUIRTLE","CLEFAIRY","CHARMANDER","MAGIKARP","GEODUDE","ABRA"],"items":["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","FLAME_ORB"],"initial":[{"name":"SQUIRTLE","x":0,"y":3,"id":"u00006"},{"name":"CHARMANDER","x":1,"y":1,"id":"u00007"},{"name":"BULBASAUR","x":2,"y":3,"id":"u00008"},{"name":"PIDGEY","x":3,"y":1,"id":"u00009"},{"name":"GEODUDE","x":4,"y":0,"id":"u00010"},{"name":"RATTATA","x":5,"y":0,"id":"u00011"},{"name":"ABRA","x":6,"y":0,"id":"u00012"},{"name":"SQUIRTLE","x":7,"y":0,"id":"u00013"}],"plan":{"traits":["WATER","ROCK"],"reserve":20,"leveling":"balanced","pick":-1,"style":"craft"},"expected":{"board":[{"name":"CHARMANDER","id":"u00007","x":5,"y":3,"items":[],"stars":1},{"name":"BULBASAUR","id":"u00008","x":4,"y":3,"items":[],"stars":1},{"name":"PIDGEY","id":"u00009","x":6,"y":0,"items":[],"stars":1},{"name":"WARTORTLE","id":"u01008","x":4,"y":1,"items":[],"stars":2},{"name":"CHARMANDER","id":"u01016","x":1,"y":3,"items":[],"stars":1},{"name":"QUAXWELL","id":"u01068","x":3,"y":3,"items":[],"stars":2},{"name":"TORCHIC","id":"u01070","x":2,"y":3,"items":[],"stars":1},{"name":"SQUIRTLE","id":"u01083","x":5,"y":0,"items":[],"stars":1},{"name":"KADABRA","id":"u01135","x":3,"y":1,"items":["DEEP_SEA_TOOTH","ROCKY_HELMET","FLAME_ORB"],"stars":2}],"shop":["TRAPINCH","TOTODILE","TOGEPI","HATENNA","BULBASAUR","DEFAULT"],"items":[],"money":6,"level":7,"xp":0,"rng":196,"uuid":1137}}]"#;
