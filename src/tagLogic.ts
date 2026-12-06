/**
 * 标签 UI 的纯逻辑（P1-9）。
 *
 * 为什么单独成文件：判定「该不该发命令、发什么参数」是打标流程里最容易出错的
 * 地方（重名漏拦、差异算错、取消确认却仍发命令），抽成无 IO、无 Vue 的纯函数
 * 后能用 node --test 直接覆盖，不必起 GUI。
 *
 * 后端契约见 specs/tag-crud/CONTRACT.md v2（只消费，不修改）。
 * 注意：这三个 interface 是 tests/contract.test.mjs 的取值来源，字段名必须与
 * Rust `#[serde(rename_all = "camelCase")]` 逐字一致，改字段要同步 hardening.rs。
 */

export interface TagInfo {
  id: string;
  name: string;
  kind: "manual" | "auto";
  color: string | null;
  photoCount: number;
}

export interface TagChange {
  changed: number;
}

export interface DeleteTagResult {
  removedRelations: number;
}

/**
 * 标签名归一化：trim + 内部连续空白折叠为单个空格；归一化后为空返回 null。
 *
 * 与后端「标签名 trim」口径一致，额外折叠内部空白是为了避免
 * 「海边 边」与「海边 边」看起来一样、却因多个空格判不成重名。
 */
export function normalizeTagName(raw: string): string | null {
  const name = (raw ?? "").replace(/\s+/g, " ").trim();
  return name.length > 0 ? name : null;
}

/**
 * 前端预校验：返回中文错误信息，`null` 表示可以提交。
 *
 * - 空名直接拒；
 * - 重名按归一化后的字符串**大小写敏感**比较（与后端 UNIQUE 一致）；
 * - 重命名时传 `selfId` 排除自身，否则改大小写/加空格会被自己挡住。
 *
 * 这只是把错误提前到输入框旁，后端校验仍是唯一权威（不替代它）。
 */
export function validateTagName(
  raw: string,
  existing: TagInfo[],
  selfId: string | null = null,
): string | null {
  const name = normalizeTagName(raw);
  if (!name) return "标签名不能为空";
  const dup = existing.find(
    (t) => t.id !== selfId && normalizeTagName(t.name) === name,
  );
  if (dup) return `标签「${name}」已存在`;
  return null;
}

/**
 * 列表排序：照片数降序 → 名称（中文排序）→ id。
 *
 * 加 id 兜底是为了「排序稳定」：同数同名时顺序不能随数据库返回顺序抖动，
 * 否则每次刷新列表都在跳。不修改入参数组。
 */
export function sortTags(tags: TagInfo[]): TagInfo[] {
  return [...tags].sort((a, b) => {
    if (b.photoCount !== a.photoCount) return b.photoCount - a.photoCount;
    const byName = a.name.localeCompare(b.name, "zh-Hans-CN");
    if (byName !== 0) return byName;
    return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
  });
}

/**
 * 勾选差异：只提交真正变化的 tagId，避免每次保存都全量重发。
 *
 * 返回顺序沿用入参顺序（新增按用户勾选顺序，移除按原顺序），
 * 便于界面提示「新增 2 · 移除 1」时数字与列表一致。
 */
export function diffTagSelection(
  current: string[],
  selected: string[],
): { toAdd: string[]; toRemove: string[] } {
  const cur = new Set(current);
  const sel = new Set(selected);
  return {
    toAdd: selected.filter((id) => !cur.has(id)),
    toRemove: current.filter((id) => !sel.has(id)),
  };
}

/** 保存按钮可用性：没有任何差异就禁用，避免无意义 IPC。 */
export function canSaveTagSelection(current: string[], selected: string[]): boolean {
  const { toAdd, toRemove } = diffTagSelection(current, selected);
  return toAdd.length > 0 || toRemove.length > 0;
}

/**
 * 删除标签确认框文案。
 *
 * 红线要求「写清会发生什么、删什么」：必须点名标签、说明关联数量、
 * 并明确原图不受影响（否则用户会以为照片被删）。
 */
export function deleteTagLines(tag: TagInfo): string[] {
  const lines = [`标签「${tag.name}」当前关联 ${tag.photoCount} 张照片。`];
  if (tag.photoCount > 0) {
    lines.push("确认后会移除这些照片与该标签的关联，照片本身与原图不受影响。");
  }
  lines.push("标签本身将被删除，此操作不可撤销；需要时可重新创建同名标签。");
  return lines;
}

/** 来源徽标文案（列表与 picker 共用，避免两处各写一遍中英文映射）。 */
export function tagKindLabel(kind: TagInfo["kind"]): string {
  return kind === "manual" ? "人工" : "自动";
}
