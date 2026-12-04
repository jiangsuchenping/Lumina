//! XMP sidecar 写回 core（P1-8，验收 N1–N9）。
//!
//! 职责边界（`specs/xmp-sidecar/DESIGN.md` §1）：
//! - 路径规则与越界防护（`sidecar_path_for` / `backup_path_for` / `ensure_within_dir`）；
//! - XML 事件树解析/合并/序列化（quick-xml，**禁止字符串 replace**）；
//! - 原子写入与备份（备份 SHA256 校验 + atomicwrites 同目录发布）；
//! - 写回 / 状态 / 导入 core（confirm/enabled 门槛在 core 入口，命令层只负责三段锁编排）。
//!
//! 红线（SPEC §6）：
//! - 原图只读：本模块从不打开原图写句柄，只读取路径与存在性；
//! - 未知 XMP 字段（元素/属性/注释/PI/前缀）只保留不解释；
//! - 单文件失败计入 failed，不中断整批，不返回命令 Err。

use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::reader::Reader;
use quick_xml::writer::Writer;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::dedupe::{photo_visible_where, visible_file_path_select};
use crate::tags::{create_tag, tag_photos};

// ---------------------------------------------------------------------------
// 常量
// ---------------------------------------------------------------------------

/// RDF 命名空间（rdf:Description / rdf:RDF / rdf:Bag / rdf:li）。
const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
/// Dublin Core 命名空间（dc:subject）。
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
/// XMP 核心命名空间（xmp:Rating）。
const XMP_NS: &str = "http://ns.adobe.com/xap/1.0/";
/// 单次 photoIds 上限（CONTRACT §1，冻结文案「单次最多处理 2000 张照片」）。
const MAX_BATCH: usize = 2000;
/// IN 子句分块（与 tags.rs 一致，SQLite 变量上限内）。
const IN_CHUNK: usize = 400;

/// 无既有 sidecar 时的最小 XMP 模板（SPEC §5.3 第 5 条）。
/// Description 上预声明 dc/xmp，merge 只需补 subject/ Rating。
const MINIMAL_XMP: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xmp="http://ns.adobe.com/xap/1.0/">
</rdf:Description>
</rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>
"#;

// ---------------------------------------------------------------------------
// 契约类型（CONTRACT §2）
// ---------------------------------------------------------------------------

/// `xmp_status` 返回体。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpStatus {
    pub enabled: bool,
    /// 已写回 sidecar 的照片数（`photos.xmp_synced_at` 非空；删 sidecar 文件不回退，重建索引后归零）。
    pub sidecar_count: i64,
    pub last_synced_at: Option<String>,
}

/// `xmp_write` 返回体：written=成功写入，skipped=原图缺失，failed=单文件失败（不中断整批）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpWriteResult {
    pub written: i64,
    pub skipped: i64,
    pub failed: i64,
}

/// `xmp_import` 返回体：tags/ratings 只计**实际变更**（重复导入幂等 → 0）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpImportResult {
    pub tags_imported: i64,
    pub ratings_imported: i64,
    pub skipped: i64,
    pub failed: i64,
}

// ---------------------------------------------------------------------------
// settings（xmp_enabled，缺省 false = 默认关闭）
// ---------------------------------------------------------------------------

fn read_enabled(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT value_json FROM settings WHERE key='xmp_enabled'",
        [],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|v| serde_json::from_str::<bool>(&v).ok())
    .unwrap_or(false)
}

fn write_enabled(conn: &Connection, enabled: bool) -> Result<(), String> {
    let v = serde_json::to_string(&enabled).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO settings(key, value_json) VALUES('xmp_enabled', ?1) \
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        params![v],
    )
    .map_err(|e| format!("更新 xmp_enabled 失败: {}", e))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 路径规则（DESIGN §3.1）
// ---------------------------------------------------------------------------

/// sidecar 路径 = `<完整原图文件名>.xmp`（同目录，稳定契约 CONTRACT §5）。
pub fn sidecar_path_for(original: &Path) -> PathBuf {
    let mut os = original.as_os_str().to_os_string();
    os.push(".xmp");
    PathBuf::from(os)
}

/// 备份路径 = `<sidecar>.bak-<UTC>`（文件名安全：微秒精度、无冒号）。
pub fn backup_path_for(sidecar: &Path, utc: &str) -> PathBuf {
    PathBuf::from(format!("{}.bak-{}", sidecar.display(), utc))
}

/// 越界防护：sidecar 必须落在原图同目录；已存在的 sidecar（含符号链接）
/// canonicalize 后仍须位于该目录内，否则拒绝（SPEC §5.5 路径越界 → failed）。
fn ensure_within_dir(original: &Path, sidecar: &Path) -> Result<(), String> {
    let op = original
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("原图路径缺少父目录")?;
    let sp = sidecar
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("sidecar 路径缺少父目录")?;
    if op != sp {
        return Err("sidecar 目录与原图不一致".into());
    }
    let canon = op
        .canonicalize()
        .map_err(|e| format!("原图目录不可访问: {}", e))?;
    if sidecar.symlink_metadata().is_ok() {
        let c = sidecar
            .canonicalize()
            .map_err(|e| format!("sidecar 不可访问: {}", e))?;
        if c.parent() != Some(canon.as_path()) {
            return Err("sidecar 越界（疑似符号链接指向目录外）".into());
        }
    }
    Ok(())
}

/// watcher `normalize` 前过滤（DESIGN §3.5）：`.xmp` 或含 `.xmp.bak-` 一律忽略，大小写不敏感。
pub fn is_sidecar_path(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    let name = name.to_string_lossy().to_lowercase();
    name.ends_with(".xmp") || name.contains(".xmp.bak-")
}

// ---------------------------------------------------------------------------
// XML 事件树（DESIGN §3.2：保留未知节点；禁止字符串 replace）
// ---------------------------------------------------------------------------

/// 元素节点：保留原始 Start/End 字节（含属性与前缀），子节点原样透传。
struct Elem {
    start: BytesStart<'static>,
    children: Vec<Node>,
    end: BytesEnd<'static>,
}

enum Node {
    /// Decl / PI / Comment / DocType / Text / CData / GeneralRef 原样保留。
    Leaf(Event<'static>),
    Elem(Elem),
    Empty(BytesStart<'static>),
}

/// 命名空间作用域：(前缀, URI) 栈；空前缀 = 默认命名空间。后出现的同前缀覆盖先出现的。
type Scope = Vec<(String, String)>;

/// 解析 XML 为事件树。`check_end_names` 默认开启：标签不匹配 → Err（§5.5 XML 非法 → failed）。
fn parse_tree(xml: &str) -> Result<Vec<Node>, String> {
    let mut reader = Reader::from_str(xml);
    let mut roots: Vec<Node> = Vec::new();
    let mut stack: Vec<(BytesStart<'static>, Vec<Node>)> = Vec::new();
    loop {
        let ev = reader
            .read_event()
            .map_err(|e| format!("XML 解析失败: {}", e))?;
        match ev {
            Event::Eof => break,
            Event::Start(s) => stack.push((s.into_owned(), Vec::new())),
            Event::End(e) => {
                let (start, children) = stack
                    .pop()
                    .ok_or("XML 结构异常：多余的结束标签".to_string())?;
                let node = Node::Elem(Elem {
                    start,
                    children,
                    end: e.into_owned(),
                });
                match stack.last_mut() {
                    Some((_, ch)) => ch.push(node),
                    None => roots.push(node),
                }
            }
            Event::Empty(s) => {
                let node = Node::Empty(s.into_owned());
                match stack.last_mut() {
                    Some((_, ch)) => ch.push(node),
                    None => roots.push(node),
                }
            }
            other => {
                let node = Node::Leaf(other.into_owned());
                match stack.last_mut() {
                    Some((_, ch)) => ch.push(node),
                    None => roots.push(node),
                }
            }
        }
    }
    if !stack.is_empty() {
        return Err("XML 结构异常：标签未闭合".into());
    }
    Ok(roots)
}

fn xml_err(e: std::io::Error) -> String {
    format!("XML 序列化失败: {}", e)
}

fn write_node(w: &mut Writer<Vec<u8>>, n: &Node) -> Result<(), String> {
    match n {
        Node::Leaf(e) => w.write_event(e.borrow()).map_err(xml_err),
        Node::Empty(s) => w.write_event(Event::Empty(s.borrow())).map_err(xml_err),
        Node::Elem(el) => {
            w.write_event(Event::Start(el.start.borrow())).map_err(xml_err)?;
            for c in &el.children {
                write_node(w, c)?;
            }
            w.write_event(Event::End(el.end.borrow())).map_err(xml_err)
        }
    }
}

fn serialize(nodes: &[Node]) -> Result<String, String> {
    let mut w = Writer::new(Vec::new());
    for n in nodes {
        write_node(&mut w, n)?;
    }
    String::from_utf8(w.into_inner()).map_err(|e| format!("sidecar 非 UTF-8: {}", e))
}

/// 把元素自身的 `xmlns*` 声明压入作用域，返回压入数（调用方负责弹出）。
fn push_xmlns(start: &BytesStart, scope: &mut Scope) -> usize {
    let mut n = 0;
    for a in start.attributes().with_checks(false) {
        let Ok(a) = a else { continue };
        let key = String::from_utf8_lossy(a.key.as_ref()).into_owned();
        let val = String::from_utf8_lossy(a.value.as_ref()).into_owned();
        if key == "xmlns" {
            scope.push((String::new(), val));
            n += 1;
        } else if let Some(p) = key.strip_prefix("xmlns:") {
            scope.push((p.to_string(), val));
            n += 1;
        }
    }
    n
}

fn ns_of<'a>(scope: &'a Scope, prefix: &str) -> Option<&'a str> {
    scope
        .iter()
        .rev()
        .find(|(p, _)| p == prefix)
        .map(|(_, u)| u.as_str())
}

fn qname_parts(raw: &[u8]) -> (String, String) {
    let s = String::from_utf8_lossy(raw);
    match s.split_once(':') {
        Some((p, l)) => (p.to_string(), l.to_string()),
        None => (String::new(), s.into_owned()),
    }
}

/// 本地名 + 命名空间匹配；前缀未声明时按字面前缀兜底（容忍未声明前缀的现实文件）。
fn matches_ns(start: &BytesStart, local: &str, ns: &str, fallback_prefix: &str, scope: &Scope) -> bool {
    let (prefix, l) = qname_parts(start.name().as_ref());
    if l != local {
        return false;
    }
    match ns_of(scope, &prefix) {
        Some(u) => u == ns,
        None => prefix == fallback_prefix,
    }
}

fn pred_desc(s: &BytesStart, sc: &Scope) -> bool {
    matches_ns(s, "Description", RDF_NS, "rdf", sc)
}
fn pred_rdf(s: &BytesStart, sc: &Scope) -> bool {
    matches_ns(s, "RDF", RDF_NS, "rdf", sc)
}
fn pred_subject(s: &BytesStart, sc: &Scope) -> bool {
    matches_ns(s, "subject", DC_NS, "dc", sc)
}
fn pred_bag(s: &BytesStart, sc: &Scope) -> bool {
    matches_ns(s, "Bag", RDF_NS, "rdf", sc)
}
fn pred_rating(s: &BytesStart, sc: &Scope) -> bool {
    matches_ns(s, "Rating", XMP_NS, "xmp", sc)
}

/// 深度优先找首个匹配元素的路径；命中时 `scope` 停留在该元素（含其自身声明），
/// 未命中时 `scope` 回到调用前状态（压栈/弹栈平衡）。
fn find_path(nodes: &[Node], scope: &mut Scope, pred: &dyn Fn(&BytesStart, &Scope) -> bool) -> Option<Vec<usize>> {
    for (i, node) in nodes.iter().enumerate() {
        if let Node::Elem(el) = node {
            let pushed = push_xmlns(&el.start, scope);
            if pred(&el.start, scope) {
                return Some(vec![i]);
            }
            if let Some(mut sub) = find_path(&el.children, scope, pred) {
                let mut path = vec![i];
                path.append(&mut sub);
                return Some(path);
            }
            for _ in 0..pushed {
                scope.pop();
            }
        }
    }
    None
}

/// 只在直接子元素中找（XMP 规范：subject/Bag/Rating 均为父元素直接子级）。
/// 命中时 `scope` 停留在该元素；未命中时平衡。
fn find_direct(nodes: &[Node], scope: &mut Scope, pred: &dyn Fn(&BytesStart, &Scope) -> bool) -> Option<usize> {
    for (i, node) in nodes.iter().enumerate() {
        if let Node::Elem(el) = node {
            let pushed = push_xmlns(&el.start, scope);
            if pred(&el.start, scope) {
                return Some(i);
            }
            for _ in 0..pushed {
                scope.pop();
            }
        }
    }
    None
}

fn get_mut<'a>(nodes: &'a mut Vec<Node>, path: &[usize]) -> Option<&'a mut Elem> {
    let (last, parents) = path.split_last()?;
    let mut cur: &mut Vec<Node> = nodes;
    for &i in parents {
        cur = match cur.get_mut(i)? {
            Node::Elem(e) => &mut e.children,
            _ => return None,
        };
    }
    match cur.get_mut(*last)? {
        Node::Elem(e) => Some(e),
        _ => None,
    }
}

fn get_ref<'a>(nodes: &'a [Node], path: &[usize]) -> Option<&'a Elem> {
    let (last, parents) = path.split_last()?;
    let mut cur: &'a [Node] = nodes;
    for &i in parents {
        cur = match cur.get(i)? {
            Node::Elem(e) => &e.children,
            _ => return None,
        };
    }
    match cur.get(*last)? {
        Node::Elem(e) => Some(e),
        _ => None,
    }
}

/// 实体引用还原（reader 把 `&amp;` 等拆成独立 GeneralRef 事件）。
fn resolve_ref(name: &str) -> String {
    match name {
        "amp" => "&".into(),
        "lt" => "<".into(),
        "gt" => ">".into(),
        "quot" => "\"".into(),
        "apos" => "'".into(),
        _ => {
            let code = name.strip_prefix('#').and_then(|rest| {
                if let Some(hex) = rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
                    u32::from_str_radix(hex, 16).ok()
                } else {
                    rest.parse::<u32>().ok()
                }
            });
            if let Some(c) = code.and_then(char::from_u32) {
                return c.to_string();
            }
            format!("&{};", name)
        }
    }
}

fn collect_text(nodes: &[Node], out: &mut String) {
    for n in nodes {
        match n {
            Node::Leaf(Event::Text(t)) => out.push_str(&t.decode().unwrap_or_default()),
            Node::Leaf(Event::CData(c)) => out.push_str(&c.decode().unwrap_or_default()),
            Node::Leaf(Event::GeneralRef(r)) => {
                out.push_str(&resolve_ref(&r.decode().unwrap_or_default()))
            }
            _ => {}
        }
    }
}

fn elem_text(el: &Elem) -> String {
    let mut s = String::new();
    collect_text(&el.children, &mut s);
    s
}

// ---------------------------------------------------------------------------
// 合并（写回方向：DB → sidecar）
// ---------------------------------------------------------------------------

fn build_description_start(scope: &Scope) -> BytesStart<'static> {
    let mut s = BytesStart::new("rdf:Description");
    s.push_attribute(("rdf:about", ""));
    if ns_of(scope, "rdf") != Some(RDF_NS) {
        s.push_attribute(("xmlns:rdf", RDF_NS));
    }
    s
}

fn build_subject_start(scope: &Scope) -> BytesStart<'static> {
    let mut s = BytesStart::new("dc:subject");
    if ns_of(scope, "dc") != Some(DC_NS) {
        s.push_attribute(("xmlns:dc", DC_NS));
    }
    s
}

fn build_bag_start(scope: &Scope) -> BytesStart<'static> {
    let mut s = BytesStart::new("rdf:Bag");
    if ns_of(scope, "rdf") != Some(RDF_NS) {
        s.push_attribute(("xmlns:rdf", RDF_NS));
    }
    s
}

fn build_rating_start(scope: &Scope) -> BytesStart<'static> {
    let mut s = BytesStart::new("xmp:Rating");
    if ns_of(scope, "xmp") != Some(XMP_NS) {
        s.push_attribute(("xmlns:xmp", XMP_NS));
    }
    s
}

fn build_li_elem(scope: &Scope, tag: &str) -> Node {
    let mut s = BytesStart::new("rdf:li");
    if ns_of(scope, "rdf") != Some(RDF_NS) {
        s.push_attribute(("xmlns:rdf", RDF_NS));
    }
    Node::Elem(Elem {
        start: s,
        children: vec![Node::Leaf(Event::Text(BytesText::new(tag).into_owned()))],
        end: BytesEnd::new("rdf:li"),
    })
}

/// 合并 manual 标签与星级到事件树（DESIGN §3.2）：
/// - `dc:subject` 的 `rdf:Bag` 清空 `rdf:li` 与空白后重写（缺失则新增）；
/// - `xmp:Rating`：rating>0 写 1..5（clamp），否则删除本模块管理的 Rating 节点；
/// - 其余节点/属性/注释/PI 一律不动。
fn merge_tree(tree: &mut Vec<Node>, tags: &[String], rating: i64) -> Result<(), String> {
    let mut scope: Scope = Vec::new();
    // —— 阶段 A：定位首个 rdf:Description；缺失则在 rdf:RDF 下新增 ——
    // 两条路径结束时 scope 都停留在 Description 作用域（含其自身声明）。
    let desc_path = match find_path(tree, &mut scope, &pred_desc) {
        Some(p) => p,
        None => {
            scope.clear();
            let rdf_path = find_path(tree, &mut scope, &pred_rdf)
                .ok_or("sidecar 缺少 rdf:RDF 结构，拒绝覆盖")?;
            let start = build_description_start(&scope);
            {
                let rdf = get_mut(tree, &rdf_path).ok_or("内部错误：定位 rdf:RDF 失败")?;
                rdf.children.push(Node::Elem(Elem {
                    start,
                    children: Vec::new(),
                    end: BytesEnd::new("rdf:Description"),
                }));
            }
            scope.clear();
            find_path(tree, &mut scope, &pred_desc)
                .ok_or("内部错误：新建 rdf:Description 失败")?
        }
    };
    let desc = get_mut(tree, &desc_path).ok_or("内部错误：定位 rdf:Description 失败")?;

    // —— 阶段 B：dc:subject（直接子级）——
    let mark = scope.len();
    let subject_rel = match find_direct(&desc.children, &mut scope, &pred_subject) {
        Some(i) => Some(i),
        None if !tags.is_empty() => {
            let start = build_subject_start(&scope);
            let _ = push_xmlns(&start, &mut scope);
            desc.children.push(Node::Elem(Elem {
                start,
                children: Vec::new(),
                end: BytesEnd::new("dc:subject"),
            }));
            Some(desc.children.len() - 1)
        }
        None => None,
    };
    if let Some(si) = subject_rel {
        let subject = get_mut(&mut desc.children, &[si])
            .ok_or("内部错误：定位 dc:subject 失败")?;
        // —— 阶段 C：rdf:Bag ——
        let bag_rel = match find_direct(&subject.children, &mut scope, &pred_bag) {
            Some(i) => i,
            None => {
                let start = build_bag_start(&scope);
                let _ = push_xmlns(&start, &mut scope);
                subject.children.push(Node::Elem(Elem {
                    start,
                    children: Vec::new(),
                    end: BytesEnd::new("rdf:Bag"),
                }));
                subject.children.len() - 1
            }
        };
        let bag = get_mut(&mut subject.children, &[bag_rel])
            .ok_or("内部错误：定位 rdf:Bag 失败")?;
        // 清空 rdf:li 与空白文本；注释/PI/其他节点保留
        bag.children.retain(|n| {
            let remove = match n {
                Node::Elem(el) => matches_ns(&el.start, "li", RDF_NS, "rdf", &scope),
                Node::Leaf(Event::Text(t)) => t.decode().map(|s| s.trim().is_empty()).unwrap_or(false),
                _ => false,
            };
            !remove
        });
        for tag in tags {
            bag.children.push(build_li_elem(&scope, tag));
        }
    }
    scope.truncate(mark);

    // —— 阶段 D：xmp:Rating（直接子级）——
    let r_idx = find_direct(&desc.children, &mut scope, &pred_rating);
    let r_text = if rating > 0 {
        Some(rating.clamp(1, 5).to_string())
    } else {
        None
    };
    match (r_idx, r_text) {
        (Some(i), Some(v)) => {
            if let Node::Elem(el) = &mut desc.children[i] {
                el.children.clear();
                el.children
                    .push(Node::Leaf(Event::Text(BytesText::new(&v).into_owned())));
            }
        }
        (Some(i), None) => {
            desc.children.remove(i);
        }
        (None, Some(v)) => {
            let start = build_rating_start(&scope);
            desc.children.push(Node::Elem(Elem {
                start,
                children: vec![Node::Leaf(Event::Text(BytesText::new(&v).into_owned()))],
                end: BytesEnd::new("xmp:Rating"),
            }));
        }
        (None, None) => {}
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 提取（导入方向：sidecar → DB）
// ---------------------------------------------------------------------------

/// 星级提取结果：0 = 合法但不写（XMP 0=未评级）；非法 = 记 failed（DESIGN §3.4）。
enum RatingVal {
    None,
    Valid(i64),
    Invalid(String),
}

pub struct SidecarData {
    tags: Vec<String>,
    rating: RatingVal,
}

fn parse_rating_text(raw: &str) -> RatingVal {
    let t = raw.trim();
    match t.parse::<i64>() {
        Ok(0) => RatingVal::None,
        Ok(v) if (1..=5).contains(&v) => RatingVal::Valid(v),
        Ok(v) => RatingVal::Invalid(format!("rating 超出 1..5: {}", v)),
        Err(_) => RatingVal::Invalid(format!("rating 非法: {:?}", t)),
    }
}

/// 从事件树提取 manual 标签与星级。结构缺失（无 rdf:Description）→ Err（记 failed，不覆盖）。
fn extract(tree: &[Node]) -> Result<SidecarData, String> {
    let mut scope: Scope = Vec::new();
    let desc_path = find_path(tree, &mut scope, &pred_desc)
        .ok_or("sidecar 缺少 rdf:Description 结构")?;
    let desc = get_ref(tree, &desc_path).ok_or("内部错误：定位 rdf:Description 失败")?;

    // dc:subject → rdf:Bag → rdf:li
    let mut tags: Vec<String> = Vec::new();
    if let Some(si) = find_direct(&desc.children, &mut scope, &pred_subject) {
        if let Node::Elem(subject) = &desc.children[si] {
            if let Some(bi) = find_direct(&subject.children, &mut scope, &pred_bag) {
                if let Node::Elem(bag) = &subject.children[bi] {
                    for n in &bag.children {
                        if let Node::Elem(el) = n {
                            if matches_ns(&el.start, "li", RDF_NS, "rdf", &scope) {
                                let t = elem_text(el).trim().to_string();
                                if !t.is_empty() && !tags.contains(&t) {
                                    tags.push(t);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // xmp:Rating：元素优先，缺省回退 Description 上的 xmp:Rating 属性（只读，不改属性）
    let mut rating = RatingVal::None;
    if let Some(ri) = find_direct(&desc.children, &mut scope, &pred_rating) {
        if let Node::Elem(el) = &desc.children[ri] {
            rating = parse_rating_text(&elem_text(el));
        }
    } else {
        for a in desc.start.attributes().with_checks(false).flatten() {
            if a.key.as_ref() == b"xmp:Rating" {
                if let Ok(v) = a.unescape_value() {
                    rating = parse_rating_text(&v);
                }
                break;
            }
        }
    }
    Ok(SidecarData { tags, rating })
}

// ---------------------------------------------------------------------------
// 目标解析（可见性复用 dedupe 三函数）
// ---------------------------------------------------------------------------

/// 目标照片：`path=None` → 原图缺失/不可见 → skipped（§5.5）。
#[derive(Debug)]
pub struct Target {
    pub photo_id: String,
    pub path: Option<PathBuf>,
}

#[derive(Debug)]
pub struct WriteTarget {
    pub photo_id: String,
    pub path: Option<PathBuf>,
    pub tags: Vec<String>,
    pub rating: i64,
}

#[derive(Debug)]
pub struct WritePlan {
    pub items: Vec<WriteTarget>,
}

#[derive(Debug)]
pub struct ImportPlan {
    pub items: Vec<Target>,
}

/// photoIds 归一：trim、去空、去重（与 tags.rs 同口径）；空 → Err，超 2000 → 冻结文案。
fn normalize_ids(ids: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for s in ids {
        let t = s.trim();
        if !t.is_empty() && !out.iter().any(|x| x == t) {
            out.push(t.to_string());
        }
    }
    if out.is_empty() {
        return Err("照片列表不能为空".into());
    }
    if out.len() > MAX_BATCH {
        return Err("单次最多处理 2000 张照片".into());
    }
    Ok(out)
}

/// 选目标照片的可见主文件（DESIGN §5.3）。`photo_ids=None` → 全部可见照片（不设上限）。
fn resolve_targets(conn: &Connection, photo_ids: Option<&[String]>) -> Result<Vec<Target>, String> {
    let visible = photo_visible_where("p");
    let fp = visible_file_path_select("p");
    let row_sql = format!(
        "SELECT p.id, {fp} AS file_path FROM photos p WHERE {{where}} ORDER BY p.id"
    );
    match photo_ids {
        Some(ids) => {
            let norm = normalize_ids(ids)?;
            let mut found: HashMap<String, Option<PathBuf>> = HashMap::new();
            for chunk in norm.chunks(IN_CHUNK) {
                let ph = (1..=chunk.len())
                    .map(|i| format!("?{}", i))
                    .collect::<Vec<_>>()
                    .join(",");
                let sql = row_sql.replace("{where}", &format!("p.id IN ({ph}) AND {visible}"));
                let mut stmt = conn
                    .prepare(&sql)
                    .map_err(|e| format!("查询目标照片失败: {}", e))?;
                let rows = stmt
                    .query_map(params_from_iter(chunk.iter()), |r| {
                        let id: String = r.get(0)?;
                        let path: Option<String> = r.get(1)?;
                        Ok((id, path.map(PathBuf::from)))
                    })
                    .map_err(|e| format!("查询目标照片失败: {}", e))?;
                for row in rows {
                    let (id, path) = row.map_err(|e| format!("读取目标照片失败: {}", e))?;
                    found.insert(id, path);
                }
            }
            // 请求顺序保持；未命中（不存在/不可见）→ path=None → skipped
            Ok(norm
                .into_iter()
                .map(|id| {
                    let path = found.get(&id).cloned().unwrap_or(None);
                    Target { photo_id: id, path }
                })
                .collect())
        }
        None => {
            let sql = row_sql.replace("{where}", &visible);
            let mut stmt = conn
                .prepare(&sql)
                .map_err(|e| format!("查询目标照片失败: {}", e))?;
            let rows = stmt
                .query_map([], |r| {
                    let id: String = r.get(0)?;
                    let path: Option<String> = r.get(1)?;
                    Ok(Target {
                        photo_id: id,
                        path: path.map(PathBuf::from),
                    })
                })
                .map_err(|e| format!("查询目标照片失败: {}", e))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("读取目标照片失败: {}", e))
        }
    }
}

fn manual_tags(conn: &Connection, photo_id: &str) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT t.name FROM photo_tags pt JOIN tags t ON t.id = pt.tag_id \
             WHERE pt.photo_id = ?1 AND pt.source = 'manual' \
             ORDER BY t.name COLLATE NOCASE, t.id",
        )
        .map_err(|e| format!("查询 manual 标签失败: {}", e))?;
    let rows = stmt
        .query_map(params![photo_id], |r| r.get::<_, String>(0))
        .map_err(|e| format!("查询 manual 标签失败: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取 manual 标签失败: {}", e))
}

// ---------------------------------------------------------------------------
// 写回 core
// ---------------------------------------------------------------------------

/// 门槛 + DB 读取（命令层第一段锁）。confirm 硬门槛在最前，未确认零副作用。
pub fn prepare_write(
    conn: &Connection,
    photo_ids: Option<&[String]>,
    confirm: bool,
) -> Result<WritePlan, String> {
    if !confirm {
        return Err("写回 XMP 需二次确认".into());
    }
    if !read_enabled(conn) {
        return Err("XMP 写回未开启".into());
    }
    let targets = resolve_targets(conn, photo_ids)?;
    let mut items = Vec::with_capacity(targets.len());
    for t in targets {
        let tags = manual_tags(conn, &t.photo_id)?;
        let rating: i64 = conn
            .query_row("SELECT rating FROM photos WHERE id = ?1", params![t.photo_id], |r| {
                r.get(0)
            })
            .unwrap_or(0);
        items.push(WriteTarget {
            photo_id: t.photo_id,
            path: t.path,
            tags,
            rating,
        });
    }
    Ok(WritePlan { items })
}

/// 单文件失败分类：Skipped=原图缺失；Failed=路径越界/XML 非法/备份冲突/写入失败。
enum ItemErr {
    Skipped,
    Failed(String),
}

fn write_item(item: &WriteTarget, fail_before_replace: bool) -> Result<(), ItemErr> {
    let Some(orig) = item.path.as_ref() else {
        return Err(ItemErr::Skipped);
    };
    if !orig.exists() {
        return Err(ItemErr::Skipped);
    }
    let sidecar = sidecar_path_for(orig);
    ensure_within_dir(orig, &sidecar).map_err(ItemErr::Failed)?;

    // 读既有 sidecar（只读）：无 → 最小模板；空 → 最小模板；有 → 解析（非法 → failed，不覆盖）
    let existing = match std::fs::read(&sidecar) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(ItemErr::Failed(format!("读取既有 sidecar 失败: {}", e))),
    };
    let mut tree = match existing.as_deref() {
        Some(bytes) if !bytes.is_empty() => {
            let s = std::str::from_utf8(bytes)
                .map_err(|_| ItemErr::Failed("sidecar 非 UTF-8".into()))?;
            parse_tree(s).map_err(ItemErr::Failed)?
        }
        _ => parse_tree(MINIMAL_XMP).map_err(ItemErr::Failed)?,
    };
    merge_tree(&mut tree, &item.tags, item.rating).map_err(ItemErr::Failed)?;
    let xml = serialize(&tree).map_err(ItemErr::Failed)?;
    atomic_write(&sidecar, &xml, fail_before_replace).map_err(ItemErr::Failed)?;
    Ok(())
}

/// 备份（既有非空）+ 原子替换。`fail_before_replace` 仅测试故障注入（N7b）：
/// 备份完成后、替换前失败 → 原 sidecar 字节不变、备份在。
fn atomic_write(sidecar: &Path, xml: &str, fail_before_replace: bool) -> Result<(), String> {
    let existing_nonempty = std::fs::metadata(sidecar).map(|m| m.len() > 0).unwrap_or(false);
    if existing_nonempty {
        let utc = chrono::Utc::now().format("%Y%m%dT%H%M%S%.6fZ").to_string();
        let backup = backup_path_for(sidecar, &utc);
        if backup.exists() {
            return Err(format!("备份已存在: {}", backup.display()));
        }
        let mut src = std::fs::File::open(sidecar)
            .map_err(|e| format!("打开原 sidecar 失败: {}", e))?;
        let mut dst = std::fs::File::create(&backup)
            .map_err(|e| format!("创建备份失败: {}", e))?;
        std::io::copy(&mut src, &mut dst)
            .map_err(|e| format!("备份复制失败: {}", e))?;
        dst.sync_all()
            .map_err(|e| format!("备份 sync 失败: {}", e))?;
        drop(dst);
        let h1 = crate::hash::file_sha256(sidecar)
            .map_err(|e| format!("原 sidecar 哈希失败: {}", e))?;
        let h2 = crate::hash::file_sha256(&backup)
            .map_err(|e| format!("备份哈希失败: {}", e))?;
        if h1 != h2 {
            let _ = std::fs::remove_file(&backup);
            return Err("备份 SHA256 校验不一致".into());
        }
    }
    if fail_before_replace {
        return Err("故障注入：替换前失败".into());
    }
    let af = atomicwrites::AtomicFile::new(
        sidecar,
        atomicwrites::OverwriteBehavior::AllowOverwrite,
    );
    af.write(|f| f.write_all(xml.as_bytes())).map_err(|e| match e {
        atomicwrites::Error::Internal(e) => format!("原子写入内部错误: {}", e),
        atomicwrites::Error::User(e) => format!("原子写入失败: {}", e),
    })
}

/// 文件 IO 段（命令层第二段锁：不持有 conn）。返回成功写入的 photo_id 供 mark_synced。
pub fn execute_write(plan: &WritePlan) -> (XmpWriteResult, Vec<String>) {
    execute_write_inner(plan, false)
}

fn execute_write_inner(plan: &WritePlan, fail_before_replace: bool) -> (XmpWriteResult, Vec<String>) {
    let mut res = XmpWriteResult {
        written: 0,
        skipped: 0,
        failed: 0,
    };
    let mut written_ids: Vec<String> = Vec::new();
    for item in &plan.items {
        match write_item(item, fail_before_replace) {
            Ok(()) => {
                res.written += 1;
                written_ids.push(item.photo_id.clone());
            }
            Err(ItemErr::Skipped) => res.skipped += 1,
            Err(ItemErr::Failed(msg)) => {
                res.failed += 1;
                crate::log_error!("[xmp] 写回失败 {}: {}", item.photo_id, msg);
            }
        }
    }
    (res, written_ids)
}

/// DB 更新时间（命令层第三段锁）。单文件写入失败不影响其余照片的时间戳。
pub fn mark_synced(conn: &Connection, ids: &[String]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let now = chrono::Utc::now().to_rfc3339();
    for chunk in ids.chunks(IN_CHUNK) {
        let ph = vec!["?"; chunk.len()].join(",");
        let sql = format!("UPDATE photos SET xmp_synced_at = ?1 WHERE id IN ({ph})");
        let mut bound: Vec<String> = Vec::with_capacity(chunk.len() + 1);
        bound.push(now.clone());
        bound.extend_from_slice(chunk);
        conn.execute(&sql, params_from_iter(bound.iter()))
            .map_err(|e| format!("更新 xmp_synced_at 失败: {}", e))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 状态 / 开关
// ---------------------------------------------------------------------------

/// `xmp_status` core（sync 命令直接调用）。
pub fn status_core(conn: &Connection) -> Result<XmpStatus, String> {
    let enabled = read_enabled(conn);
    let sidecar_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM photos WHERE xmp_synced_at IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .map_err(|e| format!("统计 sidecar 失败: {}", e))?;
    let last_synced_at: Option<String> = conn
        .query_row("SELECT MAX(xmp_synced_at) FROM photos", [], |r| r.get(0))
        .map_err(|e| format!("查询最近同步时间失败: {}", e))?;
    Ok(XmpStatus {
        enabled,
        sidecar_count,
        last_synced_at,
    })
}

/// `xmp_set_enabled` core：confirm 硬门槛（开启与关闭同文案，CONTRACT §3）。
pub fn set_enabled_core(conn: &Connection, enabled: bool, confirm: bool) -> Result<(), String> {
    if !confirm {
        return Err("更改 XMP 设置需二次确认".into());
    }
    write_enabled(conn, enabled)
}

// ---------------------------------------------------------------------------
// 导入 core
// ---------------------------------------------------------------------------

/// 门槛 + 目标解析（命令层第一段锁）。
pub fn prepare_import(
    conn: &Connection,
    photo_ids: Option<&[String]>,
    confirm: bool,
) -> Result<ImportPlan, String> {
    if !confirm {
        return Err("导入 XMP 需二次确认".into());
    }
    if !read_enabled(conn) {
        return Err("XMP 写回未开启".into());
    }
    let items = resolve_targets(conn, photo_ids)?;
    Ok(ImportPlan { items })
}

/// 单文件导入结果：Ok=已解析；Skipped=原图或 sidecar 缺失；Failed=越界/XML 非法。
pub enum ItemOutcome {
    Ok(SidecarData),
    Skipped,
    Failed(String),
}

fn read_sidecar_data(orig: &Path) -> ItemOutcome {
    let sidecar = sidecar_path_for(orig);
    if let Err(e) = ensure_within_dir(orig, &sidecar) {
        return ItemOutcome::Failed(e);
    }
    let bytes = match std::fs::read(&sidecar) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ItemOutcome::Skipped,
        Err(e) => return ItemOutcome::Failed(format!("读取 sidecar 失败: {}", e)),
    };
    if bytes.is_empty() {
        return ItemOutcome::Skipped;
    }
    let s = match std::str::from_utf8(&bytes) {
        Ok(s) => s,
        Err(_) => return ItemOutcome::Failed("sidecar 非 UTF-8".into()),
    };
    match parse_tree(s) {
        Err(e) => ItemOutcome::Failed(e),
        Ok(tree) => match extract(&tree) {
            Ok(d) => ItemOutcome::Ok(d),
            Err(e) => ItemOutcome::Failed(e),
        },
    }
}

/// 文件 IO 段（命令层第二段锁：不持有 conn）。
pub fn execute_import(plan: &ImportPlan) -> Vec<(String, ItemOutcome)> {
    plan.items
        .iter()
        .map(|item| {
            let outcome = match &item.path {
                None => ItemOutcome::Skipped,
                Some(p) if !p.exists() => ItemOutcome::Skipped,
                Some(p) => read_sidecar_data(p),
            };
            (item.photo_id.clone(), outcome)
        })
        .collect()
}

fn get_or_create_tag_id(conn: &Connection, name: &str) -> Result<String, String> {
    let existing: Option<String> = conn
        .query_row("SELECT id FROM tags WHERE name = ?1", params![name], |r| r.get(0))
        .optional()
        .map_err(|e| format!("查询标签失败: {}", e))?;
    match existing {
        Some(id) => Ok(id),
        None => Ok(create_tag(conn, name, "manual")?.id),
    }
}

/// DB 写入段（命令层第三段锁）：补 manual 标签 + 写星级，只计实际变更（重复导入幂等）。
pub fn apply_import(
    conn: &Connection,
    outcomes: Vec<(String, ItemOutcome)>,
) -> Result<XmpImportResult, String> {
    let mut res = XmpImportResult {
        tags_imported: 0,
        ratings_imported: 0,
        skipped: 0,
        failed: 0,
    };
    for (photo_id, outcome) in outcomes {
        match outcome {
            ItemOutcome::Skipped => res.skipped += 1,
            ItemOutcome::Failed(msg) => {
                res.failed += 1;
                crate::log_error!("[xmp] 导入失败 {}: {}", photo_id, msg);
            }
            ItemOutcome::Ok(data) => {
                for tag in &data.tags {
                    let tag_id = get_or_create_tag_id(conn, tag)?;
                    // 已是 manual 关联 → 跳过：MANUAL_UPSERT 的 DO UPDATE 会把
                    // 重复行也计成 changed=1，直接调会破坏「重复导入幂等」。
                    let already: Option<String> = conn
                        .query_row(
                            "SELECT source FROM photo_tags WHERE photo_id=?1 AND tag_id=?2",
                            params![photo_id, tag_id],
                            |r| r.get(0),
                        )
                        .optional()
                        .map_err(|e| format!("查询 photo_tags 失败: {}", e))?;
                    if already.as_deref() == Some("manual") {
                        continue;
                    }
                    let ch = tag_photos(conn, std::slice::from_ref(&photo_id), &tag_id, "manual")?;
                    res.tags_imported += ch.changed;
                }
                match data.rating {
                    RatingVal::Valid(v) => {
                        let cur: i64 = conn
                            .query_row(
                                "SELECT rating FROM photos WHERE id = ?1",
                                params![photo_id],
                                |r| r.get(0),
                            )
                            .optional()
                            .map_err(|e| format!("查询 rating 失败: {}", e))?
                            .unwrap_or(0);
                        if cur != v {
                            conn.execute(
                                "UPDATE photos SET rating = ?1 WHERE id = ?2",
                                params![v, photo_id],
                            )
                            .map_err(|e| format!("写入 rating 失败: {}", e))?;
                            res.ratings_imported += 1;
                        }
                    }
                    RatingVal::Invalid(msg) => {
                        res.failed += 1;
                        crate::log_error!("[xmp] 导入 rating 失败 {}: {}", photo_id, msg);
                    }
                    RatingVal::None => {}
                }
            }
        }
    }
    Ok(res)
}

// ---------------------------------------------------------------------------
// 单测（N1–N8；N9 见 tests/hardening.rs 与 tests/contract.test.mjs）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn mem_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&conn).unwrap();
        conn
    }

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lumina-xmp-{}-{}", tag, ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 造一张真实 PNG（1×1，image crate 编码）+ photos/files 行，返回 (photo_id, 文件路径)。
    fn seed_photo(conn: &Connection, dir: &Path, name: &str) -> (String, PathBuf) {
        let path = dir.join(name);
        image::DynamicImage::new_rgb8(1, 1).save(&path).unwrap();
        let photo_id = ulid::Ulid::new().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO photos(id, content_hash, created_at, updated_at) VALUES(?1, ?2, ?3, ?4)",
            params![photo_id, ulid::Ulid::new().to_string(), now, now],
        )
        .unwrap();
        let size = std::fs::metadata(&path).unwrap().len() as i64;
        conn.execute(
            "INSERT INTO files(id, photo_id, path, size_bytes, mtime, file_type) \
             VALUES(?1, ?2, ?3, ?4, ?5, 'image')",
            params![ulid::Ulid::new().to_string(), photo_id, path.to_string_lossy(), size, now],
        )
        .unwrap();
        (photo_id, path)
    }

    fn add_manual_tag(conn: &Connection, photo_id: &str, name: &str) {
        let t = create_tag(conn, name, "manual").unwrap();
        tag_photos(conn, &[photo_id.to_string()], &t.id, "manual").unwrap();
    }

    /// 一步写回（门槛 → 文件 → 时间戳），测试便捷入口。
    fn write_once(conn: &Connection, ids: Option<&[String]>) -> (XmpWriteResult, Vec<String>) {
        let plan = prepare_write(conn, ids, true).unwrap();
        let (res, written) = execute_write(&plan);
        if !written.is_empty() {
            mark_synced(conn, &written).unwrap();
        }
        (res, written)
    }

    /// 一步导入（门槛 → 文件 → DB）。
    fn import_once(conn: &Connection, ids: Option<&[String]>) -> XmpImportResult {
        let plan = prepare_import(conn, ids, true).unwrap();
        let outcomes = execute_import(&plan);
        apply_import(conn, outcomes).unwrap()
    }

    fn backup_files(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().contains(".xmp.bak-"))
                    .unwrap_or(false)
            })
            .collect()
    }

    /// 测试辅助：按本地名取子树并序列化（N5 节点对比）。
    fn serialize_subtree(nodes: &[Node], local: &str) -> Option<String> {
        for n in nodes {
            if let Node::Elem(e) = n {
                let name = String::from_utf8_lossy(e.start.name().as_ref()).into_owned();
                if name == local || name.ends_with(&format!(":{}", local)) {
                    let mut w = Writer::new(Vec::new());
                    write_node(&mut w, n).unwrap();
                    return Some(String::from_utf8(w.into_inner()).unwrap());
                }
                if let Some(s) = serialize_subtree(&e.children, local) {
                    return Some(s);
                }
            }
        }
        None
    }

    #[test]
    fn serde_keys_match_contract() {
        // CONTRACT §2：三个结果结构键名（camelCase）
        let v = serde_json::to_value(XmpStatus {
            enabled: false,
            sidecar_count: 0,
            last_synced_at: None,
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"enabled": false, "sidecarCount": 0, "lastSyncedAt": null})
        );
        let v = serde_json::to_value(XmpWriteResult {
            written: 1,
            skipped: 2,
            failed: 3,
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"written": 1, "skipped": 2, "failed": 3})
        );
        let v = serde_json::to_value(XmpImportResult {
            tags_imported: 1,
            ratings_imported: 2,
            skipped: 3,
            failed: 4,
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"tagsImported": 1, "ratingsImported": 2, "skipped": 3, "failed": 4})
        );
    }

    /// N1：默认关闭；开关关时写回被拒且零文件。
    #[test]
    fn xmp_write_requires_enabled() {
        let conn = mem_conn();
        let dir = tmp_dir("n1");
        let (pid, path) = seed_photo(&conn, &dir, "a.png");

        // TC-N1a：新 settings → enabled=false
        let st = status_core(&conn).unwrap();
        assert!(!st.enabled, "XMP 缺省必须关闭");
        assert_eq!(st.sidecar_count, 0);
        assert_eq!(st.last_synced_at, None);

        // TC-N1b：开关关 + write confirm=true → Err（未开启），0 个 sidecar 文件
        let err = prepare_write(&conn, Some(&[pid.clone()]), true).unwrap_err();
        assert_eq!(err, "XMP 写回未开启");
        assert!(!sidecar_path_for(&path).exists(), "未开启时不得产生 sidecar");
        assert_eq!(backup_files(&dir).len(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// N2：开启必须 confirm；未确认时 settings 不变。
    #[test]
    fn xmp_enable_requires_confirm() {
        let conn = mem_conn();

        let err = set_enabled_core(&conn, true, false).unwrap_err();
        assert_eq!(err, "更改 XMP 设置需二次确认");
        assert!(!status_core(&conn).unwrap().enabled, "未确认时 settings 不变");

        set_enabled_core(&conn, true, true).unwrap();
        assert!(status_core(&conn).unwrap().enabled);

        // 关闭同样需要 confirm（CONTRACT §1：开启/写回/导入 confirm 均为硬门槛）
        let err = set_enabled_core(&conn, false, false).unwrap_err();
        assert_eq!(err, "更改 XMP 设置需二次确认");
        assert!(status_core(&conn).unwrap().enabled, "未确认时 settings 不变");
    }

    /// N3：写回/导入 confirm=false → 冻结文案 Err，零文件、DB 不变。
    #[test]
    fn xmp_commands_require_confirm() {
        let conn = mem_conn();
        let dir = tmp_dir("n3");
        let (pid, path) = seed_photo(&conn, &dir, "a.png");
        set_enabled_core(&conn, true, true).unwrap();

        // TC-N3a：开启 + write confirm=false → Err，0 文件
        let err = prepare_write(&conn, Some(&[pid.clone()]), false).unwrap_err();
        assert_eq!(err, "写回 XMP 需二次确认");
        assert!(!sidecar_path_for(&path).exists());

        // TC-N3b：开启 + import confirm=false → Err，DB 不变
        let tags_before: i64 = conn
            .query_row("SELECT COUNT(*) FROM photo_tags", [], |r| r.get(0))
            .unwrap();
        let rating_before: i64 = conn
            .query_row("SELECT rating FROM photos WHERE id=?1", params![pid], |r| r.get(0))
            .unwrap();
        let err = prepare_import(&conn, Some(&[pid.clone()]), false).unwrap_err();
        assert_eq!(err, "导入 XMP 需二次确认");
        let tags_after: i64 = conn
            .query_row("SELECT COUNT(*) FROM photo_tags", [], |r| r.get(0))
            .unwrap();
        let rating_after: i64 = conn
            .query_row("SELECT rating FROM photos WHERE id=?1", params![pid], |r| r.get(0))
            .unwrap();
        assert_eq!(tags_before, tags_after, "未确认导入 DB 必须不变");
        assert_eq!(rating_before, rating_after, "未确认导入 DB 必须不变");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// N4：build→parse 往返一致；特殊字符转义无注入；sidecar 命名精确。
    #[test]
    fn xmp_roundtrip_and_escape() {
        let conn = mem_conn();
        let dir = tmp_dir("n4");
        let (pid, path) = seed_photo(&conn, &dir, "IMG_001.jpg");
        set_enabled_core(&conn, true, true).unwrap();

        // TC-N4c：IMG_001.jpg → IMG_001.jpg.xmp
        let sc = sidecar_path_for(&path);
        assert_eq!(sc.file_name().unwrap().to_string_lossy(), "IMG_001.jpg.xmp");
        let sc2 = sidecar_path_for(Path::new("IMG_001.jpg"));
        assert_eq!(sc2, PathBuf::from("IMG_001.jpg.xmp"));

        // TC-N4a：2 标签 + rating 4 → 往返一致
        add_manual_tag(&conn, &pid, "beijing");
        add_manual_tag(&conn, &pid, "travel");
        conn.execute("UPDATE photos SET rating=4 WHERE id=?1", params![pid]).unwrap();
        let (res, _) = write_once(&conn, Some(&[pid.clone()]));
        assert_eq!(res.written, 1);
        let xml = std::fs::read_to_string(&sc).unwrap();
        let data = extract(&parse_tree(&xml).unwrap()).unwrap();
        assert_eq!(data.tags.len(), 2);
        assert!(data.tags.contains(&"beijing".to_string()));
        assert!(data.tags.contains(&"travel".to_string()));
        assert!(matches!(data.rating, RatingVal::Valid(4)), "rating 4 应往返一致");
        assert!(xml.contains("<xmp:Rating>4</xmp:Rating>"));

        // TC-N4b：特殊字符转义还原、无注入
        let evil = "\"><script>alert('x')</script>&中'\"";
        add_manual_tag(&conn, &pid, evil);
        conn.execute("UPDATE photos SET rating=2 WHERE id=?1", params![pid]).unwrap();
        let (res, _) = write_once(&conn, Some(&[pid.clone()]));
        assert_eq!(res.written, 1);
        let xml = std::fs::read_to_string(&sc).unwrap();
        assert!(!xml.contains("<script>"), "原始尖括号必须被转义，禁止注入: {}", xml);
        assert!(xml.contains("&lt;script&gt;"));
        let data = extract(&parse_tree(&xml).unwrap()).unwrap();
        assert!(data.tags.contains(&evil.to_string()), "特殊字符必须原样还原");
        assert!(matches!(data.rating, RatingVal::Valid(2)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// N5：lr:/注释/PI/额外属性全部保留（子树序列化前后一致）。
    #[test]
    fn xmp_write_preserves_unknown_nodes() {
        let conn = mem_conn();
        let dir = tmp_dir("n5");
        let (pid, path) = seed_photo(&conn, &dir, "a.png");
        set_enabled_core(&conn, true, true).unwrap();

        let fixture = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<!--保留注释 -->
<?my-pi keep-me?>
<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:lr="http://ns.adobe.com/lightroom/1.0/" dc:format="image/jpeg" xmp:CreatorTool="Lr">
<lr:hierarchicalSubject><rdf:Bag><rdf:li>place|beijing</rdf:li></rdf:Bag></lr:hierarchicalSubject>
<dc:subject><rdf:Bag><rdf:li>old-tag</rdf:li></rdf:Bag></dc:subject>
</rdf:Description>
</rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>
"#;
        let sc = sidecar_path_for(&path);
        std::fs::write(&sc, fixture).unwrap();

        add_manual_tag(&conn, &pid, "new1");
        conn.execute("UPDATE photos SET rating=3 WHERE id=?1", params![pid]).unwrap();
        let (res, _) = write_once(&conn, Some(&[pid.clone()]));
        assert_eq!(res.written, 1);

        let out = std::fs::read_to_string(&sc).unwrap();
        let out_tree = parse_tree(&out).unwrap();
        let in_tree = parse_tree(fixture).unwrap();

        // 未知子树节点对比一致
        let before = serialize_subtree(&in_tree, "hierarchicalSubject").unwrap();
        let after = serialize_subtree(&out_tree, "hierarchicalSubject").unwrap();
        assert_eq!(before, after, "lr:hierarchicalSubject 子树必须原样保留");
        // 注释 / PI / 额外属性 / xmlns 前缀保留
        assert!(out.contains("<!--保留注释 -->"), "注释必须保留");
        assert!(out.contains("<?my-pi keep-me?>"), "PI 必须保留");
        assert!(out.contains("dc:format=\"image/jpeg\""), "额外属性必须保留");
        assert!(out.contains("xmp:CreatorTool=\"Lr\""), "额外属性必须保留");
        assert!(
            out.contains("xmlns:lr=\"http://ns.adobe.com/lightroom/1.0/\""),
            "未知前缀声明必须保留"
        );
        // 本模块管理的节点已更新
        assert!(out.contains("<rdf:li>new1</rdf:li>"), "新标签应写入");
        assert!(!out.contains("old-tag"), "旧标签应被清空");
        assert!(out.contains("<xmp:Rating>3</xmp:Rating>"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// N6：导入恢复标签与星级；缺失 sidecar 记 skipped；重复导入幂等。
    #[test]
    fn xmp_import_restores_tags_and_ratings() {
        let conn = mem_conn();
        let dir = tmp_dir("n6");
        let (pid1, path1) = seed_photo(&conn, &dir, "a.png");
        let (pid2, _path2) = seed_photo(&conn, &dir, "b.png");
        set_enabled_core(&conn, true, true).unwrap();

        // TC-N6a：sidecar 2 标签 + rating5 → import → 2 + 1
        let fixture = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xmp="http://ns.adobe.com/xap/1.0/">
<dc:subject><rdf:Bag><rdf:li>tag-a</rdf:li><rdf:li>tag-b</rdf:li></rdf:Bag></dc:subject>
<xmp:Rating>5</xmp:Rating>
</rdf:Description>
</rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>
"#;
        std::fs::write(sidecar_path_for(&path1), fixture).unwrap();

        let r = import_once(&conn, Some(&[pid1.clone()]));
        assert_eq!(r.tags_imported, 2, "2 个标签应导入");
        assert_eq!(r.ratings_imported, 1, "星级 5 应导入");
        assert_eq!(r.skipped, 0);
        assert_eq!(r.failed, 0);
        let tag_cnt: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM photo_tags WHERE photo_id=?1 AND source='manual'",
                params![pid1],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tag_cnt, 2);
        let rating: i64 = conn
            .query_row("SELECT rating FROM photos WHERE id=?1", params![pid1], |r| r.get(0))
            .unwrap();
        assert_eq!(rating, 5);

        // 重复导入幂等 → changed=0（DESIGN §3.4）
        let r2 = import_once(&conn, Some(&[pid1.clone()]));
        assert_eq!(r2.tags_imported, 0, "重复导入标签必须幂等");
        assert_eq!(r2.ratings_imported, 0, "重复导入星级必须幂等");

        // TC-N6b：无 sidecar → skipped=1
        let r3 = import_once(&conn, Some(&[pid2.clone()]));
        assert_eq!(r3.skipped, 1);
        assert_eq!(r3.tags_imported, 0);
        assert_eq!(r3.ratings_imported, 0);
        assert_eq!(r3.failed, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// N7：既有 sidecar 生成唯一备份并更新；故障注入时原字节不变、备份在。
    #[test]
    fn xmp_atomic_write_and_backup() {
        let conn = mem_conn();
        let dir = tmp_dir("n7");
        let (pid, path) = seed_photo(&conn, &dir, "a.png");
        set_enabled_core(&conn, true, true).unwrap();
        let sc = sidecar_path_for(&path);

        // TC-N7a：首次写入（无既有 → 无备份），再次写入 → 恰好 1 个备份 + sidecar 更新
        add_manual_tag(&conn, &pid, "v1");
        let (res, _) = write_once(&conn, Some(&[pid.clone()]));
        assert_eq!(res.written, 1);
        assert_eq!(backup_files(&dir).len(), 0, "首次写入不应产生备份");
        let first = std::fs::read(&sc).unwrap();

        add_manual_tag(&conn, &pid, "v2");
        let (res, _) = write_once(&conn, Some(&[pid.clone()]));
        assert_eq!(res.written, 1);
        let backups = backup_files(&dir);
        assert_eq!(backups.len(), 1, "既有 sidecar 写入必须恰好产生 1 个备份");
        assert_eq!(
            std::fs::read(&backups[0]).unwrap(),
            first,
            "备份内容必须等于写入前的原 sidecar"
        );
        // 证据（TESTPLAN §6）：备份文件名与哈希
        eprintln!(
            "[证据 N7a] 备份 1 个 = {} sha256={}",
            backups[0].file_name().unwrap().to_string_lossy(),
            crate::hash::file_sha256(&backups[0]).unwrap()
        );
        let second = std::fs::read(&sc).unwrap();
        assert_ne!(first, second, "sidecar 应已更新");
        assert!(String::from_utf8_lossy(&second).contains("<rdf:li>v2</rdf:li>"));

        // TC-N7b：故障注入（替换前失败）→ 原 sidecar 字节不变、备份在
        let before = std::fs::read(&sc).unwrap();
        let plan = prepare_write(&conn, Some(&[pid.clone()]), true).unwrap();
        let (res, written) = execute_write_inner(&plan, true);
        assert_eq!(res.written, 0, "注入失败时不得计为 written");
        assert_eq!(res.failed, 1);
        assert!(written.is_empty());
        assert_eq!(
            std::fs::read(&sc).unwrap(),
            before,
            "替换前失败必须保持原 sidecar 字节不变（不截断）"
        );
        let backups = backup_files(&dir);
        assert_eq!(backups.len(), 2, "注入路径也应先完成备份（备份在）");
        assert!(
            backups.iter().any(|b| std::fs::read(b).unwrap() == before),
            "应存在内容为原 sidecar 的备份"
        );
        // 证据（TESTPLAN §6）：故障注入输出 —— 注入后原 sidecar 字节不变、备份数 2
        eprintln!(
            "[证据 N7b] 注入替换前失败：written=0 failed={} 原 sidecar 字节不变={} 备份数={}",
            res.failed,
            std::fs::read(&sc).unwrap() == before,
            backups.len()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// N8：原图 SHA256 前后一致；sidecar/备份命中 watcher 过滤谓词。
    #[test]
    fn xmp_never_changes_original() {
        let conn = mem_conn();
        let dir = tmp_dir("n8");
        let (pid, path) = seed_photo(&conn, &dir, "real.png");
        set_enabled_core(&conn, true, true).unwrap();

        let h1 = crate::hash::file_sha256(&path).unwrap();
        add_manual_tag(&conn, &pid, "keep");
        conn.execute("UPDATE photos SET rating=5 WHERE id=?1", params![pid]).unwrap();
        let (res, _) = write_once(&conn, Some(&[pid.clone()]));
        assert_eq!(res.written, 1);
        let h2 = crate::hash::file_sha256(&path).unwrap();
        assert_eq!(h1, h2, "写回绝不允许改动原图字节");
        // 证据（TESTPLAN §6）：原图 SHA256 写回前后一致
        eprintln!("[证据 N8] 原图 SHA256 写回前={} 写回后={} 一致={}", h1, h2, h1 == h2);

        // sidecar 与备份被 watcher 忽略（DESIGN §3.5；watcher 侧单测见 watcher.rs）
        let sc = sidecar_path_for(&path);
        assert!(is_sidecar_path(&sc), "sidecar 应被 watcher 过滤");
        assert!(
            is_sidecar_path(&backup_path_for(&sc, "20261204T000000.000000Z")),
            "备份应被 watcher 过滤"
        );
        assert!(
            is_sidecar_path(Path::new("C:/pics/A.JPG.XMP")),
            "过滤必须大小写不敏感"
        );
        assert!(!is_sidecar_path(&path), "原图不得被过滤");
        assert!(!is_sidecar_path(Path::new("C:/pics/xmp.jpg")), "普通图片不得被过滤");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
