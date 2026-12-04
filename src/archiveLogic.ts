// 规则归档纯逻辑（P2-1，TASKS T4.1）。
// 表单校验与后端 validate_rule 同口径（文案一致），结果/进度文案集中一处。
// 依赖：零（纯函数，node --experimental-strip-types 可直测）。

export interface RuleForm {
  name: string;
  takenFrom: string; // "" = 不限
  takenTo: string;
  minRating: number; // 0..5，0=不限
  tagIds: string[];
  targetRoot: string;
  byMonth: boolean;
}

export function emptyRuleForm(): RuleForm {
  return {
    name: "",
    takenFrom: "",
    takenTo: "",
    minRating: 0,
    tagIds: [],
    targetRoot: "",
    byMonth: true,
  };
}

/** 严格 YYYY-MM-DD（先卡长度与连字符，再校验真实日历日期）。 */
export function isValidDate(s: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(s)) return false;
  const [y, m, d] = s.split("-").map(Number);
  if (m < 1 || m > 12) return false;
  const dim = new Date(Date.UTC(y, m, 0)).getUTCDate();
  return d >= 1 && d <= dim;
}

/** 表单校验（与后端 CONTRACT §3 文案一致），返回错误列表；空数组=通过。 */
export function validateRuleForm(form: RuleForm): string[] {
  const errs: string[] = [];
  if (!form.name.trim()) errs.push("规则名称不能为空");
  if (!(form.minRating >= 0 && form.minRating <= 5)) errs.push("星级取值范围为 0-5");
  if (form.takenFrom && !isValidDate(form.takenFrom)) errs.push("归档日期范围无效");
  if (form.takenTo && !isValidDate(form.takenTo)) errs.push("归档日期范围无效");
  if (form.takenFrom && form.takenTo && form.takenFrom > form.takenTo) {
    errs.push("归档日期范围无效");
  }
  if (!form.targetRoot.trim()) errs.push("归档目标目录无效");
  if (form.tagIds.length > 500) errs.push("标签最多 500 个");
  return errs;
}

/** 表单 → 命令入参（空日期转 null，去空标签）。 */
export function toRulePayload(
  form: RuleForm,
  id: string,
  createdAt: string,
): {
  id: string;
  name: string;
  takenFrom: string | null;
  takenTo: string | null;
  minRating: number;
  tagIds: string[];
  targetRoot: string;
  byMonth: boolean;
  createdAt: string;
  updatedAt: string;
} {
  return {
    id,
    name: form.name.trim(),
    takenFrom: form.takenFrom || null,
    takenTo: form.takenTo || null,
    minRating: form.minRating,
    tagIds: [...new Set(form.tagIds.map((t) => t.trim()).filter(Boolean))],
    targetRoot: form.targetRoot.trim(),
    byMonth: form.byMonth,
    createdAt,
    updatedAt: "",
  };
}

export function formatProgress(done: number, total: number): string {
  const pct = total > 0 ? Math.floor((done / total) * 100) : 100;
  return `归档中 ${done}/${total}（${pct}%）`;
}

export function formatExecResult(r: { moved: number; skipped: number; failed: number }): string {
  return `归档完成：移动 ${r.moved} · 跳过 ${r.skipped} · 失败 ${r.failed}`;
}

export function formatUndoResult(r: { restored: number; skipped: number; failed: number }): string {
  return `撤销完成：还原 ${r.restored} · 跳过 ${r.skipped} · 失败 ${r.failed}`;
}

/** 预览摘要文案（空结果不报错，给明确的零态提示）。 */
export function formatPreviewSummary(total: number, targetRoot: string): string {
  if (total === 0) return "没有匹配的照片";
  return `将归档 ${total} 张到 ${targetRoot}`;
}
