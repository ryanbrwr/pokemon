use pac_fleet::process::Result;
use regex::Regex;
use serde_json::{Value as V, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};
static INDEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\[Pkm\.([A-Z0-9_]+)\]: "([0-9-]+)""#).unwrap());
static POKEMON: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^/board-art/pokemon/([0-9][0-9_-]*\.png)$").unwrap());
static PORTRAIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^/board-art/portrait/((?:[0-9]{4}/)+Normal\.png)$").unwrap());
static ITEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^/board-art/item/([A-Z0-9_]+\.png)$").unwrap());
fn assets(root: &Path) -> PathBuf {
    root.join(".full-upstream/app/public/src/assets")
}
pub fn art(root: &Path, path: &str) -> Option<PathBuf> {
    [
        (&*POKEMON, "pokemons"),
        (&*PORTRAIT, "portraits"),
        (&*ITEM, "item{tps}"),
    ]
    .into_iter()
    .find_map(|(re, d)| {
        Some(
            assets(root)
                .join(d)
                .join(re.captures(path)?.get(1)?.as_str()),
        )
    })
}
fn indices(root: &Path) -> Result<HashMap<String, String>> {
    let s = fs::read_to_string(root.join(".full-upstream/app/types/enum/Pokemon.ts"))
        .map_err(|e| e.to_string())?;
    let section = s
        .split_once("export const PkmIndex:")
        .ok_or("missing Pokémon index")?
        .1
        .split("\n}")
        .next()
        .unwrap();
    Ok(INDEX
        .captures_iter(section)
        .map(|c| (c[1].into(), c[2].into()))
        .collect())
}
fn sprite(root: &Path, index: &str, shiny: bool) -> Result<V> {
    let Some(atlas) = fs::read(assets(root).join("pokemons").join(format!("{index}.json")))
        .ok()
        .and_then(|b| serde_json::from_slice::<V>(&b).ok())
    else {
        return Ok(V::Null);
    };
    let palette = if shiny { "Shiny" } else { "Normal" };
    for pose in ["Idle", "Walk"] {
        let target = format!("{palette}/{pose}/Anim/0/0000");
        for t in atlas["textures"]
            .as_array()
            .ok_or("missing atlas textures")?
        {
            for f in t["frames"].as_array().ok_or("missing atlas frames")? {
                if f.get("rotated").ok_or("missing rotation")? == false && f["filename"] == target {
                    return Ok(
                        json!({"src":format!("/board-art/pokemon/{}",t["image"].as_str().ok_or("missing atlas image")?),"sheet":t.get("size").ok_or("missing sheet size")?,"frame":f.get("frame").ok_or("missing sprite frame")?}),
                    );
                }
            }
        }
    }
    Ok(V::Null)
}
pub fn training(root: &Path, wave: u64) -> Result<V> {
    let archive = fs::read(root.join(format!(
        ".full-build/distributed-rl/wave-{wave}/training-boards.json"
    )))
    .ok()
    .and_then(|b| serde_json::from_slice::<V>(&b).ok())
    .filter(V::is_object)
    .unwrap_or_else(|| json!({}));
    let mut best = vec![];
    for m in archive["matches"].as_array().into_iter().flatten() {
        let mut learner = None;
        for b in m["finalBoards"].as_array().ok_or("missing finalBoards")? {
            if b.get("policy").ok_or("missing board policy")? == "learner" {
                let place = b["place"].as_i64().ok_or("missing placement")?;
                if learner.is_none_or(|(p, _)| place < p) {
                    learner = Some((place, b))
                }
            }
        }
        if let Some((place, b)) = learner {
            best.push((place, b, m.get("seed").ok_or("missing match seed")?))
        }
    }
    best.sort_by_key(|(p, _, _)| *p);
    let mut indices_cache = None;
    let mut sprites = HashMap::new();
    let mut boards = vec![];
    for (place, b, seed) in best.into_iter().take(6) {
        let side = &b["side"];
        let mut units = vec![];
        for u in side["units"].as_array().ok_or("missing board units")? {
            let name = u["name"].as_str().ok_or("missing unit name")?;
            if indices_cache.is_none() {
                indices_cache = Some(indices(root)?)
            }
            let index = indices_cache
                .as_ref()
                .unwrap()
                .get(name)
                .map(String::as_str)
                .unwrap_or("0000");
            let shiny = u["values"]["shiny"] == true;
            let key = (index.to_string(), shiny);
            if !sprites.contains_key(&key) {
                sprites.insert(key.clone(), sprite(root, index, shiny)?);
            }
            let portrait = if matches!(
                index.split_once('-'),
                Some(("0670" | "0669", "0001" | "0002" | "0003" | "0004"))
            ) {
                index[..4].into()
            } else {
                index.replace('-', "/")
            };
            units.push(json!({"name":name,"x":u.get("x").ok_or("missing unit x")?,"y":u.get("y").ok_or("missing unit y")?,"stars":u.get("stars").ok_or("missing stars")?,"items":u.get("items").cloned().unwrap_or(json!([])),"sprite":sprites[&key],"portrait":format!("/board-art/portrait/{portrait}/Normal.png")}))
        }
        boards.push(json!({"seed":seed,"place":place,"stage":b.get("stage").ok_or("missing stage")?,"level":side.get("level").ok_or("missing level")?,"units":units,"items":side.get("items").cloned().unwrap_or(json!([]))}))
    }
    Ok(json!({"replayed":archive.get("replayed").cloned().unwrap_or(false.into()),"boards":boards}))
}
