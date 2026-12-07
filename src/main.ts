import { createApp } from "vue";
import App from "./App.vue";
import { applyTheme, readTheme } from "./themeLogic";

// 主题在挂载前贴好：实测首个含内容的帧已是深色（约 79ms），
// 只剩 bundle 加载前那段空白页仍是亮底——那属于浏览器默认底色，不是界面闪白。
applyTheme(document.documentElement, readTheme((k) => localStorage.getItem(k)));

createApp(App).mount("#app");
