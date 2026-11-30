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

interface FaceMember {
  face_id: string;
  photo_id: string;
  quality: number | null;
  blur_score: number | null;
  noise_score: number | null;
  is_excluded: boolean;
  source: string;
}

interface PersonCluster {
  person_id: string;
  display_name: string | null;
  is_locked: boolean;
  is_hidden: boolean;
  face_count: number;
  cover_photo_id: string | null;
  member_photo_ids: string[];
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
const message = ref("");
const expandedId = ref<string | null>(null);
const busy = ref("");
const progress = ref({ done: 0, total: 0 });

// 二次确认弹窗状态：null=不显示；enable=启用；disable=停用并删除数据
const confirmKind = ref<"enable" | "disable" | null>(null);

// 改归属弹窗：目标人脸
const reassignTarget = ref<FaceMember | null>(null);

let unlistenProgress: UnlistenFn | null = null;

const persons = computed(() => album.value?.persons ?? []);
const unassigned = computed(() => album.value?.unassigned ?? []);

const stateText = computed(() => {
  if (!enabled.value) return "人脸识别未启用";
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
      if (p.cover_photo_id) await loadThumb(p.cover_photo_id);
    }
  } catch (e) {
    message.value = `读取人物簇失败：${e}`;
  }
}

async function refreshStatus() {
  try {
    status.value = await invoke<FaceStatus>("face_status");
  } catch {
    status.value = null;
  }
}

/** 初始化：读取开关状态（默认关闭），并订阅识别进度。 */
async function init() {
  try {
    const r = await invoke<{ enabled: boolean }>("get_face_enabled");
    enabled.value = !!r.enabled;
  } catch {
    enabled.value = false;
  }
  await refreshStatus();
  if (enabled.value) await refreshAlbum();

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

onBeforeUnmount(() => {
  if (unlistenProgress) unlistenProgress();
});

// ===== 二次确认：启用 =====

const enableLines = [
  "将在**本机离线**对已扫描的照片做人脸检测与特征提取，全程不上传任何照片或特征。",
  "人脸特征向量（128 维）与人脸位置坐标会写入本地索引数据库，供人物相册分组使用。",
  "你手动命名、锁定的人物簇会作为人工修正结果保留，重整聚类时不会被自动改动。",
  "原图**永不移动、永不重命名、永不删除**，索引是可随时重建的衍生数据。",
  "停用该功能时，将**删除全部人脸数据**（特征、位置、人物簇与命名），此操作不可撤销。",
];

// ===== 二次确认：停用（删除数据） =====

const disableLines = [
  "将**删除全部人脸数据**：人脸特征向量、人脸位置、人物簇分组、你设置的人物名称与锁定状态。",
  "已扫描的**原始照片与缩略图不受影响**，Lumina 不会修改或删除任何原图。",
  "如果你只是想临时关掉识别，可以直接关闭应用窗口；再次打开时设置会保留。",
  "重新启用后需要重新执行「识别照片」与「聚类」才能重建人物相册。",
];

async function applyEnable() {
  try {
    await invoke("set_face_enabled", { enabled: true, confirm: true });
    enabled.value = true;
    confirmKind.value = null;
    message.value = "人脸识别已启用。请加载模型后执行「识别照片」。";
    await refreshStatus();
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
      personId: person.person_id,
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
      personId: person.person_id,
      locked: !person.is_locked,
    });
    message.value = person.is_locked
      ? "已解锁：下次重整聚类时该簇成员可能被调整"
      : "已锁定：重整聚类时该簇成员关系将被冻结";
    await refreshAlbum();
  } catch (e) {
    message.value = `操作失败：${e}`;
  }
}

async function excludeFace(member: FaceMember) {
  try {
    await invoke("set_face_excluded", { faceId: member.face_id, excluded: true });
    message.value = "已排除该人脸（不再参与聚类，可重新识别恢复）";
    await refreshAlbum();
  } catch (e) {
    message.value = `排除失败：${e}`;
  }
}

async function restoreFace(member: FaceMember) {
  try {
    await invoke("set_face_excluded", { faceId: member.face_id, excluded: false });
    message.value = "已恢复该人脸";
    await refreshAlbum();
  } catch (e) {
    message.value = `恢复失败：${e}`;
  }
}

async function moveFace(member: FaceMember, personId: string) {
  try {
    await invoke("reassign_face", { faceId: member.face_id, personId });
    message.value = "已改归属（人工修正，重整聚类时不会被自动改动）";
    reassignTarget.value = null;
    await refreshAlbum();
  } catch (e) {
    message.value = `改归属失败：${e}`;
  }
}

async function removeFromCluster(member: FaceMember) {
  try {
    await invoke("unassign_face", { faceId: member.face_id });
    message.value = "已从人物簇移出，回到待确认区";
    reassignTarget.value = null;
    await refreshAlbum();
  } catch (e) {
    message.value = `移出失败：${e}`;
  }
}

function openReassign(member: FaceMember) {
  reassignTarget.value = member;
  loadThumb(member.photo_id);
}

async function toggleExpand(person: PersonCluster) {
  if (expandedId.value === person.person_id) {
    expandedId.value = null;
    return;
  }
  expandedId.value = person.person_id;
  for (const pid of person.member_photo_ids) await loadThumb(pid);
}

function personLabel(person: PersonCluster): string {
  return person.display_name || `人物 ${person.person_id.slice(-6)}`;
}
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
          <button class="fbtn primary" @click="confirmKind = 'enable'">启用人脸识别</button>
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

    <!-- 未启用：隐私说明 + 启用入口 -->
    <div v-if="!enabled" class="face-gate">
      <div class="gate-icon">🔒</div>
      <h3>人脸识别默认关闭</h3>
      <p>
        人脸属于高敏感隐私数据。启用后 Lumina 会在这台电脑上离线运行
        <b>YuNet 人脸检测</b> 与 <b>SFace 人脸识别</b> 模型（均来自 OpenCV 官方模型库，Apache-2.0，可商用），
        对已扫描的照片提取人脸特征，用于把同一个人的照片聚成人物相册。
      </p>
      <ul class="gate-points">
        <li>照片与人脸特征<b>全程不出本机</b>，不联网、不上传。</li>
        <li>原图<b>永不移动、永不重命名、永不删除</b>。</li>
        <li>特征与人物簇写入本地索引库，属于<b>可随时重建的衍生数据</b>。</li>
        <li>随时可以停用并<b>一键清除全部人脸数据</b>。</li>
      </ul>
      <button class="fbtn primary big" @click="confirmKind = 'enable'">我了解，启用人脸识别</button>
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
        <article v-for="person in persons" :key="person.person_id" class="person-card">
          <div class="person-cover" @click="toggleExpand(person)">
            <img v-if="person.cover_photo_id && thumbUrls[person.cover_photo_id]"
                 :src="thumbUrls[person.cover_photo_id]" alt="" />
            <div v-else class="cover-placeholder">👤</div>
            <span class="person-count">{{ person.face_count }}</span>
            <span v-if="person.is_locked" class="lock-badge" title="已锁定：重整聚类时不改动">🔒</span>
          </div>

          <div class="person-row">
            <input
              class="person-name"
              :value="person.display_name || ''"
              :placeholder="`人物 ${person.person_id.slice(-6)}`"
              @change="rename(person, $event)"
              @click.stop
            />
            <button
              class="lock-btn"
              :class="{ on: person.is_locked }"
              :title="person.is_locked ? '已锁定，点击解锁' : '锁定：重整聚类时不改动该簇'"
              @click="toggleLock(person)"
            >{{ person.is_locked ? "🔒" : "🔓" }}</button>
          </div>

          <!-- 成员明细：人脸粒度 -->
          <div v-if="expandedId === person.person_id" class="member-list">
            <div v-for="m in person.members" :key="m.face_id" class="member">
              <img v-if="thumbUrls[m.photo_id]" :src="thumbUrls[m.photo_id]" class="member-thumb"
                   @click="openReassign(m)" />
              <div v-else class="member-thumb placeholder" @click="openReassign(m)">?</div>
              <div class="member-tools">
                <button class="mini" title="改归属到其他人物簇" @click="openReassign(m)">改</button>
                <button class="mini danger" title="排除该人脸（误检）" @click="excludeFace(m)">✕</button>
              </div>
              <span class="member-tag" :class="{ manual: m.source === 'user' }">
                {{ m.source === "user" ? "人工" : "自动" }}
                <template v-if="m.quality !== null"> · 质{{ Math.round(m.quality * 100) }}</template>
              </span>
            </div>
            <div v-if="!person.members.length" class="member-empty">该簇暂无成员</div>
          </div>
        </article>
      </div>

      <!-- 未分配人脸：待确认区 -->
      <section v-if="unassigned.length" class="unassigned">
        <h3>待确认人脸 <span class="badge">{{ unassigned.length }}</span></h3>
        <p class="hint">这些脸还没有归入任何人物簇。可以手动归类，或排除误检（画作、雕像等）。</p>
        <div class="unassigned-grid">
          <div v-for="m in unassigned" :key="m.face_id" class="member">
            <img v-if="thumbUrls[m.photo_id]" :src="thumbUrls[m.photo_id]" class="member-thumb"
                 @click="openReassign(m)" />
            <div v-else class="member-thumb placeholder" @click="openReassign(m)">?</div>
            <div class="member-tools">
              <button class="mini" title="归入某个人物簇" @click="openReassign(m)">＋</button>
              <button class="mini danger" title="排除该人脸" @click="excludeFace(m)">✕</button>
            </div>
          </div>
        </div>
      </section>
    </template>

    <!-- 二次确认：启用 -->
    <ConfirmDialog
      :open="confirmKind === 'enable'"
      title="启用 人脸识别？"
      :lines="enableLines"
      confirm-text="我已了解，启用"
      @confirm="applyEnable"
      @cancel="confirmKind = null"
    />

    <!-- 二次确认：停用并删除数据 -->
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
          <img v-if="thumbUrls[reassignTarget.photo_id]" :src="thumbUrls[reassignTarget.photo_id]" alt="" />
          <div>
            <strong>改归属</strong>
            <span>把这张人脸归入哪个人物簇？</span>
          </div>
          <button class="reassign-close" @click="reassignTarget = null" title="关闭">✕</button>
        </div>
        <p class="reassign-note">该操作会记为人工修正，重整聚类时不会被自动改动。</p>
        <div class="reassign-list">
          <button
            v-for="p in persons"
            :key="p.person_id"
            class="reassign-item"
            @click="moveFace(reassignTarget!, p.person_id)"
          >
            <img v-if="p.cover_photo_id && thumbUrls[p.cover_photo_id]" :src="thumbUrls[p.cover_photo_id]" alt="" />
            <span>{{ personLabel(p) }}</span>
            <small>{{ p.face_count }} 张</small>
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
.face-state { display: flex; align-items: center; gap: 8px; font-size: 13px; color: #5a6172; }
.dot { width: 9px; height: 9px; border-radius: 50%; display: inline-block; }
.dot.ok { background: #2ecc71; }
.dot.warn { background: #e8a33d; }
.dot.off { background: #c8ccd5; }
.face-version { font-size: 11px; color: #aab0bd; }
.face-actions { display: flex; gap: 8px; flex-wrap: wrap; }
.fbtn {
  border: 1px solid #d8dce5; background: #fff; color: #4b5568;
  border-radius: 6px; padding: 6px 12px; font-size: 12px; cursor: pointer;
}
.fbtn:hover:not(:disabled) { background: #f4f5f8; }
.fbtn:disabled { opacity: 0.5; cursor: default; }
.fbtn.primary { background: #4b7bec; border-color: #4b7bec; color: #fff; font-weight: 600; }
.fbtn.primary:hover:not(:disabled) { background: #3f6edb; }
.fbtn.danger { color: #d9534f; border-color: #e8c2c1; }
.fbtn.danger:hover:not(:disabled) { background: #fdf1f0; }
.fbtn.big { padding: 10px 22px; font-size: 13px; margin-top: 6px; }
.face-message {
  margin-bottom: 12px; padding: 9px 13px; font-size: 12px;
  background: #eef3ff; color: #3d5bd0; border-radius: 6px;
}
.face-progress { margin-bottom: 12px; font-size: 12px; color: #8a6d1f; }

/* 未启用 / 未就绪的引导面板 */
.face-gate {
  background: #fff; border: 1px solid #eceef2; border-radius: 10px;
  padding: 30px 34px; max-width: 720px; margin: 20px auto; text-align: left;
}
.gate-icon { font-size: 32px; }
.face-gate h3 { margin: 8px 0 10px; font-size: 16px; color: #1f2430; }
.face-gate p { margin: 0 0 10px; font-size: 13px; line-height: 1.8; color: #5a6172; }
.gate-points { margin: 0 0 8px; padding-left: 18px; font-size: 13px; line-height: 1.9; color: #5a6172; }
.gate-hint { font-size: 12px !important; color: #8a90a0 !important; }
.face-gate code {
  background: #f1f3f7; padding: 1px 5px; border-radius: 4px;
  font-size: 12px; color: #4b5568;
}

/* 人物簇网格 */
.person-grid {
  display: grid; grid-template-columns: repeat(auto-fill, minmax(210px, 1fr));
  gap: 14px; align-content: start;
}
.person-card {
  background: #fff; border: 1px solid #eceef2; border-radius: 10px;
  overflow: hidden; display: flex; flex-direction: column;
}
.person-cover {
  position: relative; aspect-ratio: 4 / 3; background: #eef0f4;
  display: grid; place-items: center; cursor: pointer; overflow: hidden;
}
.person-cover img { width: 100%; height: 100%; object-fit: cover; }
.cover-placeholder { font-size: 34px; color: #c4c9d4; }
.person-count {
  position: absolute; right: 8px; bottom: 8px;
  background: rgba(20, 24, 33, 0.72); color: #fff;
  font-size: 11px; padding: 2px 8px; border-radius: 10px;
}
.lock-badge { position: absolute; left: 8px; top: 8px; font-size: 14px; }
.person-row {
  display: flex; align-items: center; gap: 6px; padding: 8px 10px;
  border-top: 1px solid #f2f3f6;
}
.person-name {
  flex: 1; min-width: 0; border: 1px solid transparent; background: transparent;
  font-size: 13px; color: #1f2430; padding: 3px 6px; border-radius: 5px;
}
.person-name:hover { border-color: #e2e5eb; }
.person-name:focus { outline: none; border-color: #4b7bec; background: #fff; }
.lock-btn {
  border: none; background: transparent; cursor: pointer; font-size: 14px;
  padding: 2px 4px; border-radius: 4px; opacity: 0.55;
}
.lock-btn:hover { opacity: 1; background: #f1f3f7; }
.lock-btn.on { opacity: 1; }

/* 成员明细 */
.member-list {
  border-top: 1px dashed #e8eaef; padding: 10px;
  display: grid; grid-template-columns: repeat(auto-fill, minmax(76px, 1fr)); gap: 8px;
}
.member { position: relative; }
.member-thumb {
  width: 100%; aspect-ratio: 1 / 1; object-fit: cover;
  border-radius: 5px; cursor: pointer; display: block; background: #eef0f4;
}
.member-thumb.placeholder {
  display: grid; place-items: center; color: #b6bcc9; font-size: 14px;
}
.member-tools {
  position: absolute; top: 3px; right: 3px; display: flex; gap: 3px;
  opacity: 0; transition: opacity 0.12s;
}
.member:hover .member-tools { opacity: 1; }
.mini {
  border: none; background: rgba(20, 24, 33, 0.75); color: #fff;
  font-size: 10px; width: 18px; height: 18px; border-radius: 4px; cursor: pointer;
  display: grid; place-items: center; padding: 0;
}
.mini.danger { background: rgba(217, 83, 79, 0.9); }
.member-tag {
  display: block; font-size: 10px; color: #aab0bd; margin-top: 2px;
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
}
.member-tag.manual { color: #d9822b; font-weight: 600; }
.member-empty { font-size: 12px; color: #aab0bd; grid-column: 1 / -1; }

/* 待确认区 */
.unassigned {
  margin-top: 22px; background: #fff; border: 1px solid #eceef2;
  border-radius: 10px; padding: 14px 16px;
}
.unassigned h3 { margin: 0 0 4px; font-size: 13px; color: #1f2430; }
.unassigned .hint { margin: 0 0 10px; font-size: 12px; color: #8a90a0; }
.badge {
  background: #eef0f4; color: #7a8192; border-radius: 8px;
  padding: 1px 7px; font-size: 11px; margin-left: 4px;
}
.unassigned-grid {
  display: grid; grid-template-columns: repeat(auto-fill, minmax(88px, 1fr)); gap: 10px;
}

/* 改归属面板 */
.reassign-backdrop {
  position: fixed; inset: 0; background: rgba(20, 24, 33, 0.4);
  display: grid; place-items: center; z-index: 1000;
}
.reassign-panel {
  width: min(420px, calc(100vw - 48px));
  background: #fff; border-radius: 10px; padding: 16px 18px;
  box-shadow: 0 12px 40px rgba(0, 0, 0, 0.22);
}
.reassign-head {
  display: flex; align-items: center; gap: 10px; margin-bottom: 6px;
}
.reassign-head img { width: 36px; height: 36px; object-fit: cover; border-radius: 5px; }
.reassign-head div { display: flex; flex-direction: column; gap: 2px; flex: 1; }
.reassign-head strong { font-size: 14px; color: #1f2430; }
.reassign-head span { font-size: 12px; color: #8a90a0; }
.reassign-close {
  border: none; background: transparent; cursor: pointer; color: #8a90a0;
  font-size: 13px; padding: 4px 6px; border-radius: 4px;
}
.reassign-close:hover { background: #f1f3f7; }
.reassign-note { margin: 0 0 10px; font-size: 12px; color: #8a90a0; }
.reassign-list { display: flex; flex-direction: column; gap: 4px; max-height: 320px; overflow-y: auto; }
.reassign-item {
  display: flex; align-items: center; gap: 8px; width: 100%;
  border: none; background: transparent; padding: 7px 8px; border-radius: 6px;
  cursor: pointer; font-size: 12px; color: #1f2430; text-align: left;
}
.reassign-item:hover { background: #f4f5f8; }
.reassign-item img { width: 26px; height: 26px; object-fit: cover; border-radius: 4px; }
.reassign-item small { margin-left: auto; color: #aab0bd; }
.reassign-item.danger { color: #d9534f; }
.reassign-empty { font-size: 12px; color: #aab0bd; padding: 8px; }
</style>
