<script setup lang="ts">
/**
 * 人物相册（阶段 4：人脸聚类）。
 *
 * 隐私红线（用户明确要求，跨项目强制）：
 * - 人脸识别**默认关闭**，必须由用户在应用内显式开启；
 * - 开启（启用隐私功能）与关闭（会删除数据）**都要二次确认**；
 *   关闭会清空 faces / persons / face_person 全部数据，属数据丢失操作；
 * - 取消 / Esc 一律视为未确认，不改变任何状态；
 * - 人脸图片与特征向量绝不写入日志或崩溃报告（本组件也不做任何 console 输出）。
 */
import { ref, computed, onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import ConfirmDialog from "./ConfirmDialog.vue";
import { openPhotoMenu } from "../photoContextMenu";

/** 点击人脸头像 → 请求打开该照片原图（由 App.vue 的查看器承接）。 */
const emit = defineEmits<{ (e: "open-photo", photoId: string): void }>();

interface FaceMember {
  faceId: string;
  photoId: string;
  quality: number | null;
  blurScore: number | null;
  noiseScore: number | null;
  isExcluded: boolean;
  source: string;
}

interface PersonCluster {
  personId: string;
  displayName: string | null;
  isLocked: boolean;
  isHidden: boolean;
  faceCount: number;
  coverPhotoId: string | null;
  memberPhotoIds: string[];
  members: FaceMember[];
}

interface FaceAlbumData {
  persons: PersonCluster[];
  unassigned: FaceMember[];
  faceTotal: number;
}

interface FaceStatus {
  version: string;
  detReady: boolean;
  recReady: boolean;
  ready: boolean;
  loaded: boolean;
  enabled: boolean;
  error: string | null;
  message: string;
  faceCount: number;
  personCount: number;
  unassignedCount: number;
  cosineThreshold: number;
}

const enabled = ref(false);
const status = ref<FaceStatus | null>(null);
const album = ref<FaceAlbumData | null>(null);
const thumbUrls = ref<Record<string, string>>({});
// 人脸裁剪图（faceId -> data URL）。人物相册显示「脸」而非整张照片。
const faceThumbs = ref<Record<string, string>>({});
const message = ref("");
const expandedId = ref<string | null>(null);
const busy = ref("");
const progress = ref({ done: 0, total: 0 });

// 二次确认弹窗状态：null=不显示；disable=停用并删除数据（唯一保留的确认点：
// 停用会删全部人脸数据。启用人脸不再弹窗——默认自动启用，2026-12-01 依用户要求）
const confirmKind = ref<"disable" | null>(null);

// 改归属弹窗：目标人脸
const reassignTarget = ref<FaceMember | null>(null);

let unlistenProgress: UnlistenFn | null = null;

const persons = computed(() => album.value?.persons ?? []);
const unassigned = computed(() => album.value?.unassigned ?? []);
// 待确认区必须把「已排除」的脸也列出来 —— 否则排除后没有任何恢复入口
// （restoreFace 曾写了却没接到模板上）。但它们不算"待确认"：
// 计数只算未排除的，列表里置灰并排到最后，按钮由「✕ 排除」换成「↺ 恢复」。
const unassignedActive = computed(() => unassigned.value.filter((m) => !m.isExcluded));
const unassignedExcluded = computed(() => unassigned.value.filter((m) => m.isExcluded));
const unassignedSorted = computed(() => [...unassignedActive.value, ...unassignedExcluded.value]);

const stateText = computed(() => {
  if (!enabled.value) return "人脸识别已停用";
  if (!status.value?.ready) return "人脸模型未就绪";
  if (!status.value?.loaded) return "人脸模型未加载";
  return `已启用 · ${status.value.faceCount} 张人脸 · ${status.value.personCount} 个人物簇`;
});

const stateDotClass = computed(() => {
  if (!enabled.value) return "off";
  return status.value?.loaded ? "ok" : "warn";
});

/** 加载某张照片的缩略图（按需、缓存）。 */
async function loadThumb(photoId: string) {
  if (!photoId || thumbUrls.value[photoId]) return;
  try {
    thumbUrls.value[photoId] = await invoke<string>("read_thumbnail", { photoId });
  } catch {
    /* 缩略图缺失显示占位 */
  }
}

/** 载入某张人脸的裁剪图（按需、缓存）。 */
async function loadFaceThumb(faceId: string) {
  if (!faceId || faceThumbs.value[faceId]) return;
  try {
    faceThumbs.value[faceId] = await invoke<string>("read_face_thumbnail", { faceId });
  } catch {
    /* 裁剪失败显示占位 */
  }
}

/** 批量预取人脸裁剪图：限并发，避免同时解码几十张原图卡住 UI。 */
async function prefetchFaceThumbs(ids: string[]) {
  const pending = [...new Set(ids)].filter((id) => id && !faceThumbs.value[id]);
  const CONCURRENCY = 4;
  for (let i = 0; i < pending.length; i += CONCURRENCY) {
    await Promise.all(pending.slice(i, i + CONCURRENCY).map(loadFaceThumb));
  }
}

/** 载入人物相册数据。 */
async function refreshAlbum() {
  if (!enabled.value) {
    album.value = null;
    return;
  }
  try {
    album.value = await invoke<FaceAlbumData>("list_persons");
    // 预取封面缩略图
    for (const p of album.value.persons) {
      if (p.coverPhotoId) await loadThumb(p.coverPhotoId);
    }
    // 后台预取全部人脸裁剪图（不阻塞本次刷新，边加载边显示）
    const faceIds: string[] = [];
    for (const p of album.value.persons) for (const m of p.members) faceIds.push(m.faceId);
    for (const m of album.value.unassigned) faceIds.push(m.faceId);
    prefetchFaceThumbs(faceIds);
  } catch (e) {
    message.value = `读取人物簇失败：${e}`;
  }
  // 相册变了，状态栏的「N 个人物簇」必须同步刷新：排除 / 移出某簇最后一张脸时，
  // 整个簇会被后端清理（空壳簇），不同步就会留下"1 个人物簇"的假状态。
  await refreshStatus();
}

async function refreshStatus() {
  try {
    status.value = await invoke<FaceStatus>("face_status");
  } catch {
    status.value = null;
  }
}

/** 初始化：读取开关状态（持久化，启用过则直接可用），并订阅识别进度。 */
async function init() {
  try {
    const r = await invoke<{ enabled: boolean }>("get_face_enabled");
    enabled.value = !!r.enabled;
  } catch {
    enabled.value = false;
  }
  await refreshStatus();
  if (enabled.value) {
    await refreshAlbum();
    // 模型加载统一由 App 启动链负责（enabled && ready 时自动加载）。
    // 这里不再触发 loadModel——组件随 tab 切换反复挂载，挂载时触发会造成
    // 「每次进人物相册都提示加载/识别」的观感。
  }

  unlistenProgress = await listen<{ done: number; total: number; finished?: boolean }>(
    "face-progress",
    (event) => {
      progress.value = {
        done: event.payload.done,
        total: event.payload.total,
      };
      if (event.payload.finished) {
        message.value = `人脸识别完成：共处理 ${event.payload.total} 张照片`;
      }
    },
  );
}

// 关键：必须挂载即初始化。此前 init() 定义了却从未绑定 onMounted，
// 导致 enabled 永远是初始 false、后端 settings 持久化读不到——
// 每次切回人物相册都显示门禁按钮（用户报障的根因）。
onMounted(init);

onBeforeUnmount(() => {
  if (unlistenProgress) unlistenProgress();
});

// ===== 停用（删除数据）确认 =====

const disableLines = [
  "将**删除全部人脸数据**：人脸特征向量、人脸位置、人物簇分组、你设置的人物名称与锁定状态。",
  "已扫描的**原始照片与缩略图不受影响**，Lumina 不会修改或删除任何原图。",
  "如果你只是想临时关掉识别，可以直接关闭应用窗口；再次打开时设置会保留。",
  "重新启用后需要重新执行「识别照片」与「聚类」才能重建人物相册。",
];

/** 直接启用人脸识别（无确认弹窗：启用不删数据且默认自动启用，用户已明确要求去掉门槛）。 */
async function enableFace() {
  try {
    await invoke("set_face_enabled", { enabled: true, confirm: true });
    enabled.value = true;
    message.value = "人脸识别已启用，正在后台加载模型并识别...";
    await refreshStatus();
    // 模型就绪即后台自动加载 + 刷新相册（识别由 App 启动链或手动触发）
    if (status.value?.ready && !status.value?.loaded) {
      loadModel();
    }
    await refreshAlbum();
  } catch (e) {
    message.value = `启用失败：${e}`;
  }
}

async function applyDisable() {
  try {
    await invoke("set_face_enabled", { enabled: false, confirm: true });
    enabled.value = false;
    confirmKind.value = null;
    album.value = null;
    expandedId.value = null;
    message.value = "人脸识别已停用，全部人脸数据已清除。";
    await refreshStatus();
  } catch (e) {
    message.value = `停用失败：${e}`;
  }
}

// ===== 模型与识别 =====

async function loadModel() {
  busy.value = "model";
  message.value = "正在加载人脸模型（YuNet 检测 + SFace 识别，含 SHA256 校验）...";
  try {
    const r = await invoke<{ loaded: boolean; cached?: boolean; ms?: number }>("load_face_model");
    message.value = `人脸模型已加载${r.cached ? "（缓存）" : ""}，耗时 ${r.ms}ms`;
    await refreshStatus();
  } catch (e) {
    message.value = `人脸模型加载失败：${e}`;
    await refreshStatus();
  } finally {
    busy.value = "";
  }
}

async function recognizeAll() {
  if (!status.value?.loaded) {
    message.value = "请先加载人脸模型";
    return;
  }
  busy.value = "recognize";
  progress.value = { done: 0, total: 0 };
  message.value = "正在识别人脸...";
  try {
    const r = await invoke<{
      processed: number;
      faces: number;
      rejected: number;
      failed: number;
      total: number;
    }>("face_photos", { limit: 500 });
    message.value =
      `人脸识别完成：处理 ${r.processed} 张照片，检出 ${r.faces} 张人脸，` +
      `其中 ${r.rejected} 张质量过低不参与聚类，失败 ${r.failed} 张`;
    await refreshStatus();
    await refreshAlbum();
  } catch (e) {
    message.value = `人脸识别失败：${e}`;
  } finally {
    busy.value = "";
  }
}

async function cluster(round: "seed" | "mid" | "dense") {
  busy.value = `cluster-${round}`;
  const label = round === "seed" ? "种子（严格，≥15 张）" : round === "mid" ? "补充（≥10 张）" : "密集（≥3 张）";
  message.value = `正在聚类（${label}）...`;
  try {
    const r = await invoke<{
      round: number;
      minFaces: number;
      threshold: number;
      attached: number;
      newPersons: number;
      newMembers: number;
      unassigned: number;
      userAssignedPreserved: number;
      lockedPersons: number;
    }>("cluster_faces", { round });
    message.value =
      `聚类完成：新增 ${r.newPersons} 个人物簇（共 ${r.newMembers} 张脸），` +
      `挂接到已有簇 ${r.attached} 张，未分配 ${r.unassigned} 张；` +
      `保留人工归属 ${r.userAssignedPreserved} 张、锁定簇 ${r.lockedPersons} 个`;
    await refreshStatus();
    await refreshAlbum();
  } catch (e) {
    message.value = `聚类失败：${e}`;
  } finally {
    busy.value = "";
  }
}

// ===== 人工修正 =====

async function rename(person: PersonCluster, ev: Event) {
  const value = (ev.target as HTMLInputElement).value.trim();
  try {
    await invoke("set_person_name", {
      personId: person.personId,
      displayName: value.length ? value : null,
    });
    message.value = value.length ? `已重命名为「${value}」` : "已清除名称";
    await refreshAlbum();
  } catch (e) {
    message.value = `重命名失败：${e}`;
    await refreshAlbum();
  }
}

async function toggleLock(person: PersonCluster) {
  try {
    await invoke("set_person_locked", {
      personId: person.personId,
      locked: !person.isLocked,
    });
    message.value = person.isLocked
      ? "已解锁：下次重整聚类时该簇成员可能被调整"
      : "已锁定：重整聚类时该簇成员关系将被冻结";
    await refreshAlbum();
  } catch (e) {
    message.value = `操作失败：${e}`;
  }
}

async function excludeFace(member: FaceMember) {
  try {
    await invoke("set_face_excluded", { faceId: member.faceId, excluded: true });
    message.value = "已排除该人脸（不再参与聚类，可重新识别恢复）";
    await refreshAlbum();
  } catch (e) {
    message.value = `排除失败：${e}`;
  }
}

async function restoreFace(member: FaceMember) {
  try {
    await invoke("set_face_excluded", { faceId: member.faceId, excluded: false });
    message.value = "已恢复该人脸";
    await refreshAlbum();
  } catch (e) {
    message.value = `恢复失败：${e}`;
  }
}

async function moveFace(member: FaceMember, personId: string) {
  try {
    await invoke("reassign_face", { faceId: member.faceId, personId });
    message.value = "已改归属（人工修正，重整聚类时不会被自动改动）";
    reassignTarget.value = null;
    await refreshAlbum();
  } catch (e) {
    message.value = `改归属失败：${e}`;
  }
}

async function removeFromCluster(member: FaceMember) {
  try {
    await invoke("unassign_face", { faceId: member.faceId });
    message.value = "已从人物簇移出，回到待确认区";
    reassignTarget.value = null;
    await refreshAlbum();
  } catch (e) {
    message.value = `移出失败：${e}`;
  }
}

function openReassign(member: FaceMember) {
  reassignTarget.value = member;
  loadThumb(member.photoId);
}

async function toggleExpand(person: PersonCluster) {
  if (expandedId.value === person.personId) {
    expandedId.value = null;
    return;
  }
  expandedId.value = person.personId;
  for (const pid of person.memberPhotoIds) await loadThumb(pid);
}

function personLabel(person: PersonCluster): string {
  return person.displayName || `人物 ${person.personId.slice(-6)}`;
}

/** 人物簇封面用该簇第一张人脸的裁剪图（而非整张照片）。 */
function personCoverFace(person: PersonCluster): string | null {
  return person.members[0]?.faceId ?? null;
}

/** 改归属列表：已命名的排前面，方便「未命名 → 已命名」合并。 */
const reassignTargets = computed(() =>
  [...persons.value].sort((a, b) => {
    const an = a.displayName ? 0 : 1;
    const bn = b.displayName ? 0 : 1;
    if (an !== bn) return an - bn;
    return b.faceCount - a.faceCount;
  }),
);
</script>

<template>
  <div class="face-album">
    <!-- 顶部状态与操作条 -->
    <div class="face-toolbar">
      <div class="face-state">
        <span class="dot" :class="stateDotClass"></span>
        <span>{{ stateText }}</span>
        <span v-if="status && status.ready" class="face-version">{{ status.version }}</span>
      </div>
      <div class="face-actions">
        <template v-if="!enabled">
          <button class="fbtn primary" @click="enableFace">重新启用人脸识别</button>
        </template>
        <template v-else>
          <button v-if="!status?.loaded" class="fbtn" :disabled="!status?.ready || !!busy" @click="loadModel">
            {{ busy === "model" ? "加载中…" : "加载模型" }}
          </button>
          <button
            v-else
            class="fbtn"
            :disabled="!!busy"
            @click="recognizeAll"
          >{{ busy === "recognize" ? "识别中…" : "识别照片" }}</button>
          <button class="fbtn" :disabled="!!busy || !album?.faceTotal" @click="cluster('seed')">聚类·种子</button>
          <button class="fbtn" :disabled="!!busy || !album?.faceTotal" @click="cluster('mid')">聚类·补充</button>
          <button class="fbtn" :disabled="!!busy || !album?.faceTotal" @click="cluster('dense')">聚类·密集</button>
          <button class="fbtn danger" :disabled="!!busy" @click="confirmKind = 'disable'">停用并清除</button>
        </template>
      </div>
    </div>

    <div v-if="message" class="face-message">{{ message }}</div>

    <!-- 已停用：说明 + 重新启用入口（不弹确认框） -->
    <div v-if="!enabled" class="face-gate">
      <div class="gate-icon">⏸</div>
      <h3>人脸识别已停用</h3>
      <p>
        之前的人脸数据已清除。重新启用后 Lumina 会在这台电脑上离线运行
        <b>YuNet 人脸检测</b> 与 <b>SFace 人脸识别</b>，重新对已扫描照片提取特征并聚类。
      </p>
      <ul class="gate-points">
        <li>照片与人脸特征<b>全程不出本机</b>，不联网、不上传。</li>
        <li>原图<b>永不移动、永不重命名、永不删除</b>。</li>
      </ul>
      <button class="fbtn primary big" @click="enableFace">重新启用人脸识别</button>
    </div>

    <!-- 模型未就绪 -->
    <div v-else-if="status && !status.ready" class="face-gate">
      <div class="gate-icon">📦</div>
      <h3>人脸模型尚未就绪</h3>
      <p>{{ status.message }}</p>
      <p class="gate-hint">
        人脸模型是可选下载资源（YuNet 检测 + SFace 识别，约 37 MB），
        放入 <code>models/face</code> 目录后即可启用，或运行
        <code>scripts/download-models.sh</code> 下载并自动校验 SHA256。
      </p>
    </div>

    <!-- 已启用：人物相册主体 -->
    <template v-else>
      <div v-if="busy === 'recognize'" class="face-progress">
        正在识别人脸 {{ progress.done }} / {{ progress.total }} 张照片
      </div>

      <div v-if="persons.length === 0" class="face-empty">
        <div class="empty-icon">👤</div>
        <p>还没有人物簇</p>
        <span v-if="!album?.faceTotal">先点「识别照片」提取人脸特征，再点「聚类」分组</span>
        <span v-else>已提取 {{ album?.faceTotal }} 张人脸，点「聚类·种子」开始分组</span>
      </div>

      <div v-else class="person-grid">
        <article v-for="person in persons" :key="person.personId" class="person-card">
          <div
            class="person-cover"
            @click="toggleExpand(person)"
            @contextmenu="openPhotoMenu($event, { photoId: person.coverPhotoId || person.members[0]?.photoId })"
          >
            <img v-if="personCoverFace(person) && faceThumbs[personCoverFace(person)!]"
                 :src="faceThumbs[personCoverFace(person)!]" alt="" />
            <div v-else class="cover-placeholder">👤</div>
            <span class="person-count">{{ person.faceCount }}</span>
            <span v-if="person.isLocked" class="lock-badge" title="已锁定：重整聚类时不改动">🔒</span>
          </div>

          <div class="person-row">
            <input
              class="person-name"
              :value="person.displayName || ''"
              :placeholder="`人物 ${person.personId.slice(-6)}`"
              @change="rename(person, $event)"
              @click.stop
            />
            <button
              class="lock-btn"
              :class="{ on: person.isLocked }"
              :title="person.isLocked ? '已锁定，点击解锁' : '锁定：重整聚类时不改动该簇'"
              @click="toggleLock(person)"
            >{{ person.isLocked ? "🔒" : "🔓" }}</button>
          </div>

          <!-- 成员明细：人脸粒度 -->
          <div v-if="expandedId === person.personId" class="member-list">
            <div v-for="m in person.members" :key="m.faceId" class="member" :class="{ excluded: m.isExcluded }">
              <img v-if="faceThumbs[m.faceId]" :src="faceThumbs[m.faceId]" class="member-thumb"
                   title="点击查看原图；右击打开文件位置" @click="emit('open-photo', m.photoId)" @contextmenu="openPhotoMenu($event, { photoId: m.photoId })" />
              <div v-else class="member-thumb placeholder" title="点击查看原图；右击打开文件位置" @contextmenu="openPhotoMenu($event, { photoId: m.photoId })"
                   @click="emit('open-photo', m.photoId)">…</div>
              <div class="member-tools">
                <button class="mini" title="改归属到其他人物簇" @click="openReassign(m)">改</button>
                <button v-if="m.isExcluded" class="mini" title="恢复该人脸（重新参与聚类）"
                        @click="restoreFace(m)">↺</button>
                <button v-else class="mini danger" title="排除该人脸（误检）" @click="excludeFace(m)">✕</button>
              </div>
              <span class="member-tag" :class="{ manual: m.source === 'user' }">
                {{ m.source === "user" ? "人工" : "自动" }}
                <template v-if="m.quality !== null"> · 质{{ Math.round(m.quality * 100) }}</template>
              </span>
              <span v-if="m.isExcluded" class="excluded-tag">已排除</span>
            </div>
            <div v-if="!person.members.length" class="member-empty">该簇暂无成员</div>
          </div>
        </article>
      </div>

      <!-- 未分配人脸：待确认区（已排除的置灰排最后，可一键恢复） -->
      <section v-if="unassigned.length" class="unassigned">
        <h3>
          待确认人脸 <span class="badge">{{ unassignedActive.length }}</span>
          <span v-if="unassignedExcluded.length" class="excluded-count">
            另有 {{ unassignedExcluded.length }} 张已排除
          </span>
        </h3>
        <p class="hint">
          点头像查看原图；悬停可「＋」归入人物（未命名的会排在最前），「✕」排除误检（画作、雕像等）；
          已排除的显示为灰色，点「↺」恢复。
        </p>
        <div class="unassigned-grid">
          <div v-for="m in unassignedSorted" :key="m.faceId" class="member" :class="{ excluded: m.isExcluded }">
            <img v-if="faceThumbs[m.faceId]" :src="faceThumbs[m.faceId]" class="member-thumb"
                 title="点击查看原图；右击打开文件位置" @click="emit('open-photo', m.photoId)" @contextmenu="openPhotoMenu($event, { photoId: m.photoId })" />
            <div v-else class="member-thumb placeholder" title="点击查看原图；右击打开文件位置" @contextmenu="openPhotoMenu($event, { photoId: m.photoId })"
                 @click="emit('open-photo', m.photoId)">…</div>
            <div class="member-tools">
              <template v-if="m.isExcluded">
                <button class="mini" title="恢复该人脸（重新参与聚类）" @click="restoreFace(m)">↺</button>
              </template>
              <template v-else>
                <button class="mini" title="归入某个人物簇" @click="openReassign(m)">＋</button>
                <button class="mini danger" title="排除该人脸" @click="excludeFace(m)">✕</button>
              </template>
            </div>
            <span v-if="m.isExcluded" class="excluded-tag">已排除</span>
          </div>
        </div>
      </section>
    </template>

    <!-- 二次确认：仅停用（删除数据）保留；启用不再弹窗 -->
    <ConfirmDialog
      :open="confirmKind === 'disable'"
      title="停用 人脸识别并清除数据？"
      :lines="disableLines"
      confirm-text="确认停用并清除"
      danger
      @confirm="applyDisable"
      @cancel="confirmKind = null"
    />

    <!-- 改归属：选择目标人物簇（独立弹窗，不用确认框，避免遮罩互相遮挡） -->
    <div v-if="reassignTarget" class="reassign-backdrop" @click.self="reassignTarget = null">
      <div class="reassign-panel" role="dialog" aria-modal="true">
        <div class="reassign-head">
          <img v-if="faceThumbs[reassignTarget.faceId]" :src="faceThumbs[reassignTarget.faceId]" alt="" />
          <div>
            <strong>改归属</strong>
            <span>把这张人脸归入哪个人物簇？</span>
          </div>
          <button class="reassign-close" @click="reassignTarget = null" title="关闭">✕</button>
        </div>
        <p class="reassign-note">该操作会记为人工修正，重整聚类时不会被自动改动。</p>
        <div class="reassign-list">
          <button
            v-for="p in reassignTargets"
            :key="p.personId"
            class="reassign-item"
            @click="moveFace(reassignTarget!, p.personId)"
          >
            <img v-if="personCoverFace(p) && faceThumbs[personCoverFace(p)!]"
                 :src="faceThumbs[personCoverFace(p)!]" alt="" />
            <span class="reassign-name" :class="{ unnamed: !p.displayName }">{{ personLabel(p) }}</span>
            <small>{{ p.faceCount }} 张</small>
          </button>
          <div v-if="!persons.length" class="reassign-empty">还没有人物簇，请先执行聚类</div>
          <button
            v-if="reassignTarget.source !== 'none'"
            class="reassign-item danger"
            @click="removeFromCluster(reassignTarget!)"
          >
            <span>↩︎ 从当前簇移出（回到待确认）</span>
          </button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.face-album { flex: 1; overflow-y: auto; padding: 16px 24px 32px; }
.face-toolbar {
  display: flex; align-items: center; justify-content: space-between;
  gap: 16px; flex-wrap: wrap; margin-bottom: 12px;
}
.face-state { display: flex; align-items: center; gap: 8px; font-size: 13px; color: var(--muted); }
.dot { width: 9px; height: 9px; border-radius: 50%; display: inline-block; }
.dot.ok { background: var(--ok-strong); }
.dot.warn { background: var(--warn-solid); }
.dot.off { background: var(--faint); }
.face-version { font-size: 11px; color: var(--faint); }
.face-actions { display: flex; gap: 8px; flex-wrap: wrap; }
.fbtn {
  border: 1px solid var(--line-strong); background: var(--panel); color: var(--muted);
  border-radius: 6px; padding: 6px 12px; font-size: 12px; cursor: pointer;
}
.fbtn:hover:not(:disabled) { background: var(--subtle); }
.fbtn:disabled { opacity: 0.5; cursor: default; }
.fbtn.primary { background: var(--accent); border-color: var(--accent); color: var(--on-solid); font-weight: 600; }
.fbtn.primary:hover:not(:disabled) { background: var(--accent-pressed); }
.fbtn.danger { color: var(--danger); border-color: var(--danger-line); }
.fbtn.danger:hover:not(:disabled) { background: var(--danger-bg); }
.fbtn.big { padding: 10px 22px; font-size: 13px; margin-top: 6px; }
.face-message {
  margin-bottom: 12px; padding: 9px 13px; font-size: 12px;
  background: var(--accent-soft); color: var(--accent-text); border-radius: 6px;
}
.face-progress { margin-bottom: 12px; font-size: 12px; color: var(--warn-text); }

/* 未启用 / 未就绪的引导面板 */
.face-gate {
  background: var(--panel); border: 1px solid var(--line-soft); border-radius: 10px;
  padding: 30px 34px; max-width: 720px; margin: 20px auto; text-align: left;
}
.gate-icon { font-size: 32px; }
.face-gate h3 { margin: 8px 0 10px; font-size: 16px; color: var(--text); }
.face-gate p { margin: 0 0 10px; font-size: 13px; line-height: 1.8; color: var(--muted); }
.gate-points { margin: 0 0 8px; padding-left: 18px; font-size: 13px; line-height: 1.9; color: var(--muted); }
.gate-hint { font-size: 12px !important; color: var(--dim) !important; }
.face-gate code {
  background: var(--subtle); padding: 1px 5px; border-radius: 4px;
  font-size: 12px; color: var(--muted);
}

/* 人物簇网格 */
.person-grid {
  display: grid; grid-template-columns: repeat(auto-fill, minmax(210px, 1fr));
  gap: 14px; align-content: start;
}
.person-card {
  background: var(--panel); border: 1px solid var(--line-soft); border-radius: 10px;
  overflow: hidden; display: flex; flex-direction: column;
}
.person-cover {
  position: relative; aspect-ratio: 1 / 1; background: var(--sunken);
  display: grid; place-items: center; cursor: pointer; overflow: hidden;
}
.person-cover img { width: 100%; height: 100%; object-fit: cover; }
.cover-placeholder { font-size: 34px; color: var(--faint); }
.person-count {
  position: absolute; right: 8px; bottom: 8px;
  background: var(--pill-photo-btn); color: var(--on-solid);
  font-size: 11px; padding: 2px 8px; border-radius: 10px;
}
.lock-badge { position: absolute; left: 8px; top: 8px; font-size: 14px; }
.person-row {
  display: flex; align-items: center; gap: 6px; padding: 8px 10px;
  border-top: 1px solid var(--subtle);
}
.person-name {
  flex: 1; min-width: 0; border: 1px solid transparent; background: transparent;
  font-size: 13px; color: var(--text); padding: 3px 6px; border-radius: 5px;
}
.person-name:hover { border-color: var(--line); }
.person-name:focus { outline: none; border-color: var(--accent); background: var(--panel); }
.lock-btn {
  border: none; background: transparent; cursor: pointer; font-size: 14px;
  padding: 2px 4px; border-radius: 4px; opacity: 0.55;
}
.lock-btn:hover { opacity: 1; background: var(--subtle); }
.lock-btn.on { opacity: 1; }

/* 成员明细 */
.member-list {
  border-top: 1px dashed var(--line); padding: 10px;
  display: grid; grid-template-columns: repeat(auto-fill, minmax(76px, 1fr)); gap: 8px;
}
.member { position: relative; }
.member-thumb {
  width: 100%; aspect-ratio: 1 / 1; object-fit: cover;
  border-radius: 5px; cursor: pointer; display: block; background: var(--sunken);
}
.member-thumb.placeholder {
  display: grid; place-items: center; color: var(--dim); font-size: 14px;
}
.member-tools {
  position: absolute; top: 3px; right: 3px; display: flex; gap: 3px;
  opacity: 0; transition: opacity 0.12s;
}
.member:hover .member-tools { opacity: 1; }
.mini {
  border: none; background: var(--pill-photo-btn); color: var(--on-solid);
  font-size: 10px; width: 18px; height: 18px; border-radius: 4px; cursor: pointer;
  display: grid; place-items: center; padding: 0;
}
.mini.danger { background: var(--danger-solid); }
.member-tag {
  display: block; font-size: 10px; color: var(--faint); margin-top: 2px;
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
}
.member-tag.manual { color: var(--warn); font-weight: 600; }
.member-empty { font-size: 12px; color: var(--faint); grid-column: 1 / -1; }
/* 已排除的人脸：置灰 + 左上角标，操作按钮常显（只有「↺ 恢复」） */
.member.excluded .member-thumb { opacity: 0.38; filter: grayscale(1); }
.member.excluded .member-tag { color: var(--line-strong); }
.member.excluded .member-tools { opacity: 1; }
.excluded-tag {
  position: absolute; left: 3px; top: 3px;
  background: var(--pill-neutral); color: var(--on-solid);
  font-size: 9px; line-height: 1.5; padding: 0 4px; border-radius: 3px;
  pointer-events: none;
}

/* 待确认区 */
.unassigned {
  margin-top: 22px; background: var(--panel); border: 1px solid var(--line-soft);
  border-radius: 10px; padding: 14px 16px;
}
.unassigned h3 { margin: 0 0 4px; font-size: 13px; color: var(--text); }
.excluded-count { margin-left: 6px; font-size: 11px; color: var(--faint); font-weight: 400; }
.unassigned .hint { margin: 0 0 10px; font-size: 12px; color: var(--dim); }
.badge {
  background: var(--sunken); color: var(--dim); border-radius: 8px;
  padding: 1px 7px; font-size: 11px; margin-left: 4px;
}
.unassigned-grid {
  display: grid; grid-template-columns: repeat(auto-fill, minmax(88px, 1fr)); gap: 10px;
}

/* 改归属面板 */
.reassign-backdrop {
  position: fixed; inset: 0; background: var(--scrim);
  display: grid; place-items: center; z-index: 1000;
}
.reassign-panel {
  width: min(420px, calc(100vw - 48px));
  background: var(--panel); border-radius: 10px; padding: 16px 18px;
  box-shadow: var(--shadow-pop);
}
.reassign-head {
  display: flex; align-items: center; gap: 10px; margin-bottom: 6px;
}
.reassign-head img { width: 36px; height: 36px; object-fit: cover; border-radius: 5px; }
.reassign-head div { display: flex; flex-direction: column; gap: 2px; flex: 1; }
.reassign-head strong { font-size: 14px; color: var(--text); }
.reassign-head span { font-size: 12px; color: var(--dim); }
.reassign-close {
  border: none; background: transparent; cursor: pointer; color: var(--dim);
  font-size: 13px; padding: 4px 6px; border-radius: 4px;
}
.reassign-close:hover { background: var(--subtle); }
.reassign-note { margin: 0 0 10px; font-size: 12px; color: var(--dim); }
.reassign-list { display: flex; flex-direction: column; gap: 4px; max-height: 320px; overflow-y: auto; }
.reassign-item {
  display: flex; align-items: center; gap: 8px; width: 100%;
  border: none; background: transparent; padding: 7px 8px; border-radius: 6px;
  cursor: pointer; font-size: 12px; color: var(--text); text-align: left;
}
.reassign-item:hover { background: var(--subtle); }
.reassign-item img { width: 26px; height: 26px; object-fit: cover; border-radius: 4px; }
.reassign-item small { margin-left: auto; color: var(--faint); }
.reassign-name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.reassign-name.unnamed { color: var(--faint); }
.reassign-item.danger { color: var(--danger); }
.reassign-empty { font-size: 12px; color: var(--faint); padding: 8px; }
</style>
