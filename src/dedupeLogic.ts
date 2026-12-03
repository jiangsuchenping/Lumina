/**
 * 去重前端纯逻辑（P1-7，验收 M2）。
 *
 * 只做入参构造与分页，不碰 invoke、不改组件状态——用 Node test 直接验证：
 * - exact 组只产生 fileId（文件级），similar 组只产生 photoId（照片级）；
 * - 保留项绝不进入 remove 列表；
 * - 未选保留项 → null（组件据此把按钮置 disabled）；
 * - 分页切片永不越界。
 *
 * groupKey 格式必须与后端 `dedupe.rs::exact_group_key / similar_group_key` 一致：
 *   exact:`<hash>` 、 similar:v1:`<threshold>`:`<representativePhotoId>`
 */

export interface DuplicateFile {
  fileId: string;
  path: string;
}

export interface DuplicateGroup {
  contentHash: string;
  photoId: string;
  name: string;
  paths: string[];
  files: DuplicateFile[];
  count: number;
}

export interface SimilarMatch {
  photoId: string;
  name: string;
  path: string;
  distance: number;
}

export interface SimilarGroup {
  photoId: string;
  name: string;
  path: string;
  matches: SimilarMatch[];
}

export interface DedupeApplyInput {
  groupKey: string;
  kind: "exact" | "similar";
  keepFileId?: string;
  removeFileIds: string[];
  keepPhotoId?: string;
  removePhotoIds: string[];
  confirm: boolean;
}

/** 组分页：每页 20 组（SPEC §5.4）。页码越界时收敛到合法范围，不抛错。 */
export const GROUP_PAGE_SIZE = 20;
/** 组内文件分页：每页最多 50 个（SPEC §5.4）。 */
export const FILE_PAGE_SIZE = 50;

/** 取第 page 页（0 起）的切片；page 为负或超界时返回边界内的合法切片。 */
export function paginate<T>(items: T[], page: number, pageSize: number): T[] {
  if (items.length === 0 || pageSize <= 0) return [];
  const maxPage = Math.ceil(items.length / pageSize) - 1;
  const p = Math.min(Math.max(0, Math.floor(page)), maxPage);
  return items.slice(p * pageSize, p * pageSize + pageSize);
}

/** 总页数（至少 1 页，空列表也返回 1 便于 UI 渲染页码条）。 */
export function pageCount(total: number, pageSize: number): number {
  if (pageSize <= 0) return 1;
  return Math.max(1, Math.ceil(total / pageSize));
}

/**
 * exact 组 apply 入参（文件级）：保留 keepFileId，其余 fileId 进 removeFileIds。
 * keepFileId 为空或不在组内 → 返回 null（按钮禁用，M2）。
 * 只生成 fileId，绝不出现 photoId 字段。
 */
export function buildApplyInput(
  group: DuplicateGroup,
  keepFileId: string | null | undefined,
): DedupeApplyInput | null {
  if (!keepFileId) return null;
  const inGroup = group.files.some((f) => f.fileId === keepFileId);
  if (!inGroup) return null;
  return {
    groupKey: `exact:${group.contentHash}`,
    kind: "exact",
    keepFileId,
    removeFileIds: group.files.filter((f) => f.fileId !== keepFileId).map((f) => f.fileId),
    removePhotoIds: [],
    // 只允许在 ConfirmDialog 确认回调里调用本函数（DESIGN §3.3）
    confirm: true,
  };
}

/**
 * similar 组 apply 入参（照片级）：保留 keepPhotoId，其余 photoId 进 removePhotoIds。
 * groupKey 必须带 threshold（与加载 similar_groups 时一致，禁止默认猜 8）。
 * keepPhotoId 为空或不在组内 → 返回 null（按钮禁用，M2）。
 */
export function buildSimilarApplyInput(
  group: SimilarGroup,
  threshold: number,
  keepPhotoId: string | null | undefined,
): DedupeApplyInput | null {
  if (!keepPhotoId) return null;
  const ids = [group.photoId, ...group.matches.map((m) => m.photoId)];
  if (!ids.includes(keepPhotoId)) return null;
  return {
    groupKey: `similar:v1:${threshold}:${group.photoId}`,
    kind: "similar",
    keepPhotoId,
    removePhotoIds: ids.filter((id) => id !== keepPhotoId),
    removeFileIds: [],
    confirm: true,
  };
}

/** 当前页可见的 photoId 集合（缩略图只加载这些，TC-M1a「只收集可见项」）。 */
export function visiblePhotoIds(groups: Array<{ photoId: string }>): string[] {
  return [...new Set(groups.map((g) => g.photoId))];
}
