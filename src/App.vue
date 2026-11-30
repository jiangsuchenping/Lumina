<script setup lang="ts">
// 阶段 0 骨架页：后续阶段替换为搜索/时间线/人物视图
const version = "0.1.0";
</script>

<template>
  <main>
    <h1>Lumina</h1>
    <p>本地 AI 照片管理工具 · v{{ version }}</p>
    <p class="hint">阶段 0 骨架 · 数据模型落地中</p>
  </main>
</template>

<style>
:root {
  font-family: system-ui, -apple-system, "Segoe UI", sans-serif;
  color: #1a1a1a;
}
body {
  margin: 0;
  display: grid;
  place-items: center;
  min-height: 100vh;
}
main {
  text-align: center;
}
h1 {
  margin-bottom: 0.25rem;
}
.hint {
  color: #666;
  font-size: 0.875rem;
}
</style>
