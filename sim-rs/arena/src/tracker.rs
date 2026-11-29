//! W&B history, summary and offline transaction records used by the research control plane.
use base64::{Engine, engine::general_purpose::STANDARD};
use md5::Md5;
use pac_fleet::process::{Result, write_atomic};
use reqwest::blocking::Client;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
const PROJECT: &str = "pokemon-auto-chess";
fn now() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap()
}
fn var(mut n: u64, out: &mut Vec<u8>) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8)
}
fn int(field: u64, n: u64, out: &mut Vec<u8>) {
    var(field << 3, out);
    var(n, out)
}
fn bytes(field: u64, b: &[u8], out: &mut Vec<u8>) {
    var(field << 3 | 2, out);
    var(b.len() as u64, out);
    out.extend(b);
}
fn string(field: u64, s: &str, out: &mut Vec<u8>) {
    bytes(field, s.as_bytes(), out);
}
fn items(v: &Value) -> Vec<u8> {
    let mut data = vec![];
    if let Some(obj) = v.as_object() {
        for (k, v) in obj {
            let mut item = vec![];
            string(1, k, &mut item);
            string(16, &v.to_string(), &mut item);
            bytes(1, &item, &mut data);
        }
    }
    data
}
struct Log {
    file: fs::File,
    pos: usize,
    count: u64,
    id: String,
}
impl Log {
    fn new(path: &Path, id: String) -> Result<Self> {
        let mut file = fs::File::create(path).map_err(|e| e.to_string())?;
        file.write_all(b":W&B\xe1\xbe\x00")
            .map_err(|e| e.to_string())?;
        Ok(Self {
            file,
            pos: 7,
            count: 0,
            id,
        })
    }
    fn record(&mut self, kind: u64, msg: &[u8]) -> Result<()> {
        let mut data = vec![];
        self.count += 1;
        int(1, self.count, &mut data);
        bytes(kind, msg, &mut data);
        let mut info = vec![];
        string(1, &self.id, &mut info);
        bytes(200, &info, &mut data);
        let mut remaining = data.as_slice();
        let mut first = true;
        loop {
            let spare = 32768 - self.pos % 32768;
            if spare <= 7 {
                self.file
                    .write_all(&vec![0; spare])
                    .map_err(|e| e.to_string())?;
                self.pos += spare;
                continue;
            }
            let n = remaining.len().min(spare - 7);
            let last = n == remaining.len();
            let typ = match (first, last) {
                (true, true) => 1,
                (true, false) => 2,
                (false, false) => 3,
                (false, true) => 4,
            };
            let mut crc = crc32fast::Hasher::new();
            crc.update(&[typ]);
            crc.update(&remaining[..n]);
            self.file
                .write_all(&crc.finalize().to_le_bytes())
                .and_then(|_| self.file.write_all(&(n as u16).to_le_bytes()))
                .and_then(|_| self.file.write_all(&[typ]))
                .and_then(|_| self.file.write_all(&remaining[..n]))
                .map_err(|e| e.to_string())?;
            self.pos += 7 + n;
            if last {
                break;
            }
            remaining = &remaining[n..];
            first = false;
        }
        self.file.flush().map_err(|e| e.to_string())
    }
}
struct Online {
    http: Client,
    base: String,
    key: String,
    entity: String,
    id: String,
}
impl Online {
    fn gql(&self, query: &str, vars: Value) -> Result<Value> {
        let v: Value = self
            .http
            .post(format!("{}/graphql", self.base))
            .basic_auth("api", Some(&self.key))
            .json(&json!({"query":query,"variables":vars}))
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.to_string())?
            .json()
            .map_err(|e| e.to_string())?;
        if v.get("errors").is_some() {
            return Err(format!("tracker GraphQL error: {}", v["errors"]));
        }
        Ok(v["data"].clone())
    }
    fn stream(&self, frame: Value) -> Result<()> {
        let url = format!(
            "{}/files/{}/{}/{}/file_stream",
            self.base, self.entity, PROJECT, self.id
        );
        for attempt in 0..3 {
            match self
                .http
                .post(&url)
                .basic_auth("api", Some(&self.key))
                .json(&frame)
                .send()
                .and_then(|r| r.error_for_status())
            {
                Ok(_) => return Ok(()),
                Err(e) if attempt == 2 => return Err(e.to_string()),
                Err(_) => std::thread::sleep(Duration::from_millis(100 << attempt)),
            }
        }
        unreachable!()
    }
    fn upload(&self, name: &str, data: Vec<u8>) -> Result<()> {
        let reply=self.gql("mutation Files($entity:String!,$project:String!,$run:String!,$files:[String!]!){createRunFiles(input:{entityName:$entity,projectName:$project,runName:$run,files:$files}){uploadHeaders files{name uploadUrl}}}",json!({"entity":self.entity,"project":PROJECT,"run":self.id,"files":[name]}))?;
        let files = &reply["createRunFiles"];
        let url = files["files"][0]["uploadUrl"]
            .as_str()
            .ok_or("missing run file upload URL")?;
        self.put(url, &files["uploadHeaders"], data)
    }
    fn put(&self, url: &str, headers: &Value, data: Vec<u8>) -> Result<()> {
        let mut request = self.http.put(url);
        for header in headers.as_array().into_iter().flatten() {
            if let Some((key, v)) = header.as_str().and_then(|s| s.split_once(':')) {
                request = request.header(key.trim(), v.trim());
            }
        }
        request
            .body(data)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn model(
        &self,
        name: &str,
        file: &str,
        body: &[u8],
        hash: &str,
        manifest_hash: &str,
    ) -> Result<()> {
        let artifact=self.gql("mutation CreateArtifact($input:CreateArtifactInput!){createArtifact(input:$input){artifact{id state}}}",json!({"input":{"artifactTypeName":"model","artifactCollectionName":name,"entityName":self.entity,"projectName":PROJECT,"runName":self.id,"digest":manifest_hash,"digestAlgorithm":"MANIFEST_MD5","aliases":[{"artifactCollectionName":name,"alias":"latest"}],"enableDigestDeduplication":true}}))?;
        let artifact = &artifact["createArtifact"]["artifact"];
        if artifact["state"] == "COMMITTED" {
            return Ok(());
        }
        let id = artifact["id"].as_str().ok_or("missing artifact id")?;
        let result=self.gql("mutation CreateArtifactManifest($input:CreateArtifactManifestInput!){createArtifactManifest(input:$input){artifactManifest{id}}}",json!({"input":{"artifactID":id,"name":"wandb_manifest.json","digest":"","entityName":self.entity,"projectName":PROJECT,"runName":self.id,"type":"FULL"}}))?;
        let manifest_id = result["createArtifactManifest"]["artifactManifest"]["id"]
            .as_str()
            .ok_or("missing artifact manifest id")?;
        let result=self.gql("mutation CreateArtifactFiles($input:CreateArtifactFilesInput!){createArtifactFiles(input:$input){files{edges{node{uploadUrl uploadHeaders artifact{id}}}}}}",json!({"input":{"artifactFiles":[{"artifactID":id,"artifactManifestID":manifest_id,"name":file,"md5":hash,"digest":hash}],"storageLayout":"V2","digestAlgorithm":"MANIFEST_MD5"}}))?;
        let f = &result["createArtifactFiles"]["files"]["edges"][0]["node"];
        let birth = f["artifact"]["id"]
            .as_str()
            .ok_or("missing file artifact id")?;
        if let Some(url) = f["uploadUrl"].as_str() {
            self.put(url, &f["uploadHeaders"], body.to_vec())?;
        }
        let manifest=serde_json::to_vec(&json!({"version":1,"storagePolicy":"wandb-storage-policy-v1","storagePolicyConfig":{"storageLayout":"V2"},"contents":{file:{"digest":hash,"size":body.len(),"birthArtifactID":birth,"skip_cache":false}}})).map_err(|e|e.to_string())?;
        let update=self.gql("mutation UpdateArtifactManifest($input:UpdateArtifactManifestInput!){updateArtifactManifest(input:$input){artifactManifest{file{uploadUrl uploadHeaders}}}}",json!({"input":{"artifactManifestID":manifest_id,"digest":STANDARD.encode(Md5::digest(&manifest))}}))?;
        let f = &update["updateArtifactManifest"]["artifactManifest"]["file"];
        self.put(
            f["uploadUrl"]
                .as_str()
                .ok_or("missing manifest upload URL")?,
            &f["uploadHeaders"],
            manifest,
        )?;
        self.gql("mutation CommitArtifact($input:CommitArtifactInput!){commitArtifact(input:$input){artifact{id}}}",json!({"input":{"artifactID":id}}))?;
        Ok(())
    }
}
pub struct Run {
    config: Value,
    log: Log,
    folder: PathBuf,
    summary: Value,
    step: u64,
    lines: u64,
    start: f64,
    online: Option<Online>,
}
fn credentials(base: &str) -> Option<String> {
    if let Ok(key) = std::env::var("WANDB_API_KEY") {
        return (!key.is_empty()).then_some(key);
    }
    let host = reqwest::Url::parse(base).ok()?.host_str()?.to_string();
    let path = std::env::var_os("NETRC")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".netrc")))?;
    let text = fs::read_to_string(path).ok()?;
    let mut tokens = text.split_whitespace();
    let mut matched = false;
    while let Some(t) = tokens.next() {
        match t {
            "machine" => matched = tokens.next() == Some(host.as_str()),
            "password" if matched => return tokens.next().map(String::from),
            _ => (),
        }
    }
    None
}
impl Run {
    pub fn start(
        root: &Path,
        name: &str,
        job: &str,
        group: &str,
        mut config: Value,
        tags: &[&str],
    ) -> Result<Self> {
        let time = now();
        let id = format!(
            "{:x}",
            Sha256::digest(format!("{name}:{}:{}", time.as_nanos(), std::process::id()))
        )[..8]
            .to_owned();
        let base = std::env::var("WANDB_BASE_URL")
            .unwrap_or_else(|_| "https://api.wandb.ai".into())
            .trim_end_matches('/')
            .to_owned();
        let token = if matches!(
            std::env::var("WANDB_MODE").unwrap_or_default().as_str(),
            "offline" | "disabled"
        ) {
            None
        } else {
            credentials(&base)
        };
        let stamp = chrono_stamp(time.as_secs());
        let folder = std::env::var_os("PAC_WANDB_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join(".full-build/wandb"))
            .join("wandb")
            .join(format!(
                "{}run-{stamp}-{id}",
                if token.is_some() { "" } else { "offline-" }
            ));
        fs::create_dir_all(folder.join("files")).map_err(|e| e.to_string())?;
        let mut log = Log::new(&folder.join(format!("run-{id}.wandb")), id.clone())?;
        config["code"] = Command::new("git")
            .args(["rev-parse", "--short", "HEAD"])
            .current_dir(root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_else(|| "uncommitted".into())
            .into();
        let mut online = token
            .map(|key| {
                Client::builder()
                    .timeout(Duration::from_secs(30))
                    .build()
                    .map(|http| Online {
                        http,
                        base,
                        key,
                        entity: std::env::var("WANDB_ENTITY").unwrap_or_default(),
                        id: id.clone(),
                    })
                    .map_err(|e| e.to_string())
            })
            .transpose()?;
        if let Some(api) = &mut online {
            if api.entity.is_empty() {
                let r = api.gql("query Viewer {viewer {entity}}", json!({}))?;
                api.entity = r["viewer"]["entity"]
                    .as_str()
                    .ok_or("tracker account has no entity")?
                    .into();
            }
            let cfg = config
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), json!({"value":v})))
                .collect::<BTreeMap<_, _>>();
            api.gql("mutation Run($p:String!,$e:String!,$id:String!,$name:String!,$group:String!,$job:String!,$cfg:JSONString!,$tags:[String!]){upsertBucket(input:{modelName:$p,entityName:$e,name:$id,displayName:$name,groupName:$group,jobType:$job,config:$cfg,tags:$tags,state:\"running\"}){bucket{id}}}",json!({"p":PROJECT,"e":api.entity,"id":id,"name":name,"group":group,"job":job,"cfg":serde_json::to_string(&cfg).unwrap(),"tags":tags}))?;
        }
        log.record(21, &[])?;
        let mut r = vec![];
        string(1, &id, &mut r);
        if let Some(api) = &online {
            string(2, &api.entity, &mut r);
        }
        string(3, PROJECT, &mut r);
        bytes(4, &items(&config), &mut r);
        string(6, group, &mut r);
        string(7, job, &mut r);
        string(8, name, &mut r);
        for t in tags {
            string(10, t, &mut r);
        }
        let mut ts = vec![];
        int(1, time.as_secs(), &mut ts);
        int(2, time.subsec_nanos() as u64, &mut ts);
        bytes(17, &ts, &mut r);
        log.record(17, &r)?;
        Ok(Self {
            config,
            log,
            folder,
            summary: json!({}),
            step: 0,
            lines: 0,
            start: time.as_secs_f64(),
            online,
        })
    }
    pub fn history_at(&mut self, step: u64, data: Value) -> Result<()> {
        self.step = step;
        self.history(data)
    }
    pub fn history(&mut self, mut data: Value) -> Result<()> {
        let time = now().as_secs_f64();
        data["_step"] = self.step.into();
        data["_timestamp"] = time.into();
        data["_runtime"] = (time - self.start).into();
        let mut record = items(&data);
        let mut step = vec![];
        int(1, self.step, &mut step);
        bytes(2, &step, &mut record);
        self.log.record(2, &record)?;
        if let Some(api) = &self.online {
            api.stream(json!({"files":{"wandb-history.jsonl":{"offset":self.lines,"content":[data.to_string()]}}}))?;
        }
        for (k, v) in data.as_object().ok_or("history entry must be an object")? {
            self.summary[k] = v.clone();
        }
        self.step += 1;
        self.lines += 1;
        Ok(())
    }
    pub fn bar(
        &mut self,
        key: &str,
        title: &str,
        columns: &[&str],
        rows: Vec<Value>,
    ) -> Result<()> {
        let table = format!("{key}_table");
        let panel = json!({"panel_type":"Vega2","panel_config":{"panelDefId":"wandb/bar/v0","fieldSettings":{"label":columns[0],"value":columns[1]},"stringSettings":{"title":title},"transform":{"name":"tableWithLeafColNames"},"userQuery":{"queryFields":[{"name":"runSets","args":[{"name":"runSets","value":"${runSets}"}],"fields":[{"name":"id","fields":[]},{"name":"name","fields":[]},{"name":"_defaultColorIndex","fields":[]},{"name":"summaryTable","args":[{"name":"tableKey","value":table}],"fields":[]}]}]}}});
        self.config["_wandb"]["visualize"][key] = panel;
        let update = json!({"_wandb":self.config["_wandb"]});
        self.log.record(5, &items(&update))?;
        if let Some(api) = &self.online {
            let cfg = self
                .config
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k, json!({"value":v})))
                .collect::<BTreeMap<_, _>>();
            api.gql("mutation Config($project:String!,$entity:String!,$name:String!,$config:JSONString!){upsertBucket(input:{modelName:$project,entityName:$entity,name:$name,config:$config}){bucket{id}}}",json!({"project":PROJECT,"entity":api.entity,"name":api.id,"config":serde_json::to_string(&cfg).unwrap()}))?;
        }
        self.table(&table, columns, rows)
    }
    pub fn table(&mut self, key: &str, columns: &[&str], rows: Vec<Value>) -> Result<()> {
        let data = serde_json::to_vec(&json!({"columns":columns,"data":rows}))
            .map_err(|e| e.to_string())?;
        let hash = format!("{:x}", Sha256::digest(&data));
        let relative = format!(
            "media/table/{}_{}_{}.table.json",
            key.replace('/', "_"),
            self.step,
            &hash[..12]
        );
        self.file(&relative, &data)?;
        self.history(json!({key:{"_type":"table-file","path":relative,"sha256":hash,"size":data.len(),"ncols":columns.len(),"nrows":rows.len()}}))
    }
    pub fn model(&mut self, name: &str, file: &str, body: &[u8]) -> Result<()> {
        let path = self.folder.join("files").join(file);
        write_atomic(&path, body)?;
        let hash = STANDARD.encode(Md5::digest(body));
        let digest = format!(
            "{:x}",
            Md5::digest(format!("wandb-artifact-manifest-v1\n{file}:{hash}\n"))
        );
        let mut entry = vec![];
        string(1, file, &mut entry);
        string(2, &hash, &mut entry);
        int(4, body.len() as u64, &mut entry);
        string(
            6,
            &path
                .canonicalize()
                .map_err(|e| e.to_string())?
                .to_string_lossy(),
            &mut entry,
        );
        let mut cfg = vec![];
        string(1, "storageLayout", &mut cfg);
        string(2, "\"V2\"", &mut cfg);
        let mut manifest = vec![];
        int(1, 1, &mut manifest);
        string(2, "wandb-storage-policy-v1", &mut manifest);
        bytes(3, &cfg, &mut manifest);
        bytes(4, &entry, &mut manifest);
        let mut record = vec![];
        string(1, &self.log.id, &mut record);
        string(2, PROJECT, &mut record);
        if let Some(api) = &self.online {
            string(3, &api.entity, &mut record);
        }
        for (k, v) in [
            (4, "model"),
            (5, name),
            (6, &digest),
            (11, "latest"),
            (20, "MANIFEST_MD5"),
        ] {
            string(k, v, &mut record);
        }
        bytes(12, &manifest, &mut record);
        int(14, 1, &mut record);
        self.log.record(8, &record)?;
        if let Some(api) = &self.online {
            api.model(name, file, body, &hash, &digest)?;
        }
        Ok(())
    }
    pub fn media(&mut self, key: &str, kind: &str, extension: &str, data: &[u8]) -> Result<()> {
        let hash = format!("{:x}", Sha256::digest(data));
        let path = format!(
            "media/{kind}/{key}_{}_{}.{extension}",
            self.step,
            &hash[..12]
        );
        self.file(&path, data)?;
        self.history(json!({key:{"_type":format!("{kind}-file"),"path":path,"sha256":hash,"size":data.len()}}))
    }
    pub fn page(
        &mut self,
        experiment: &str,
        question: &str,
        verdict: &str,
        panels: &[&str],
        games: u64,
    ) -> Result<String> {
        let mut spec: Value =
            serde_json::from_str(include_str!("report-spec.json")).map_err(|e| e.to_string())?;
        let project_id = if let Some(api) = &self.online {
            let r=api.gql("query Project($project:String!,$entity:String!){project(name:$project,entityName:$entity){internalId}}",json!({"project":PROJECT,"entity":api.entity}))?;
            r["project"]["internalId"]
                .as_u64()
                .ok_or("missing tracker project id")?
        } else {
            0
        };
        let entity = self.online.as_ref().map_or("", |a| a.entity.as_str());
        fn replace(v: &mut Value, m: &[(&str, &str)], id: u64) {
            match v {
                Value::Array(a) => {
                    for item in a {
                        replace(item, m, id)
                    }
                }
                Value::Object(a) => {
                    for item in a.values_mut() {
                        replace(item, m, id)
                    }
                }
                Value::String(s) => {
                    for (k, v) in m {
                        *s = s.replace(k, v)
                    }
                }
                Value::Number(n) if n.as_u64() == Some(999999) => *v = id.into(),
                _ => (),
            }
        }
        replace(
            &mut spec,
            &[
                ("QUESTION", question),
                ("VERDICT", verdict),
                ("ENTITY", entity),
                ("EXPERIMENT", experiment),
            ],
            project_id,
        );
        let template = spec["blocks"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find_map(|block| block["metadata"].get_mut("panelBankSectionConfig"))
            .ok_or("report lacks panel grid")?;
        let panel = template["panels"][0].clone();
        let mut y = 0;
        template["panels"] = json!(
            panels
                .iter()
                .map(|k| {
                    let mut p = panel.clone();
                    let h = if *k == "3_by_stage" { 16 } else { 10 };
                    p["layout"]["y"] = y.into();
                    p["layout"]["h"] = h.into();
                    p["__id__"] = format!("{}-{y}", self.log.id).into();
                    p["config"]["mediaKeys"] = json!([k]);
                    y += h;
                    p
                })
                .collect::<Vec<_>>()
        );
        let title = format!("{experiment}: {question}")
            .chars()
            .take(128)
            .collect::<String>();
        if let Some(api) = &self.online {
            let v=api.gql("mutation Report($input:UpsertViewInput!){upsertView(input:$input){view{id}}}",json!({"input":{"entityName":entity,"projectName":PROJECT,"name":format!("summary-{}",self.log.id),"displayName":title,"description":format!("{games} games against Craft on shared mirrored seeds."),"type":"runs","createdUsing":"WANDB_SDK","spec":spec.to_string()}}))?;
            let id = v["upsertView"]["view"]["id"]
                .as_str()
                .ok_or("tracker page missing id")?;
            let web = api.base.replace("://api.", "://");
            Ok(format!(
                "{web}/{entity}/{PROJECT}/reports/{}--{id}",
                title.replace(" ", "-")
            ))
        } else {
            let path = self.folder.join("files/report.json");
            write_atomic(
                &path,
                &serde_json::to_vec_pretty(&spec).map_err(|e| e.to_string())?,
            )?;
            Ok(path.display().to_string())
        }
    }
    pub fn file(&mut self, name: &str, data: &[u8]) -> Result<()> {
        write_atomic(&self.folder.join("files").join(name), data)?;
        let mut item = vec![];
        string(1, name, &mut item);
        let mut record = vec![];
        bytes(1, &item, &mut record);
        self.log.record(6, &record)?;
        if let Some(api) = &self.online {
            api.upload(name, data.to_vec())?;
        }
        Ok(())
    }
    pub fn finish(mut self, values: Value) -> Result<()> {
        let numeric: serde_json::Map<_, _> = values
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, v)| v.is_number())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if !numeric.is_empty() {
            self.history(numeric.into())?;
        }
        for (k, v) in values.as_object().unwrap() {
            if !v.is_null() {
                self.summary[k] = v.clone();
            }
        }
        self.log.record(3, &items(&self.summary))?;
        write_atomic(
            &self.folder.join("files/wandb-summary.json"),
            self.summary.to_string().as_bytes(),
        )?;
        if let Some(api) = &self.online {
            api.stream(json!({"files":{"wandb-summary.json":{"offset":0,"content":[self.summary.to_string()]}},"complete":true,"exitcode":0}))?;
        }
        let mut exit = vec![];
        int(
            2,
            (now().as_secs_f64() - self.start).max(0.) as u64,
            &mut exit,
        );
        self.log.record(18, &exit)?;
        self.log.record(20, &[])?;
        self.log.record(22, &[])?;
        Ok(())
    }
}
fn chrono_stamp(s: u64) -> String {
    // Gregorian civil date algorithm, from the Unix day index.
    let z = (s / 86400) as i64 + 719468;
    let era = z / 146097;
    let d = z - era * 146097;
    let y = (d - d / 1460 + d / 36524 - d / 146096) / 365;
    let doy = d - (365 * y + y / 4 - y / 100);
    let m = (5 * doy + 2) / 153;
    let day = doy - (153 * m + 2) / 5 + 1;
    let month = m + if m < 10 { 3 } else { -9 };
    let year = y + era * 400 + (month <= 2) as i64;
    format!(
        "{year:04}{month:02}{day:02}_{:02}{:02}{:02}",
        s / 3600 % 24,
        s / 60 % 60,
        s % 60
    )
}
