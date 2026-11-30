# Schema 迁移设计与验证

按 `.ai/skills/lumina-arch/SKILL.md` 第 4 节规范完成迁移：

```
【变更需求】
<描述要加的字段/表/索引，以及原因>

【交付要求】
1. 给出迁移 SQL，必须满足：
   - 新字段有 DEFAULT 值或可空，旧库可原地迁移
   - 不做破坏性变更（删列、改列类型）
   - 衍生数据带 model_version / engine_version
   - 人工结果字段用 is_locked / source='user' 保护
2. 给出回滚 SQL。
3. 实际执行验证：用 Python sqlite3 建旧库样本 → 执行迁移 → 检查新列存在 → 插入/查询验证。
4. 同步更新 docs/Lumina-技术评审与修订方案.md 第 6.2 节的基准 DDL。
5. 输出验证命令的真实输出，禁止只写不测或伪造结果。
```

schema 是 Lumina 的地基，ID 不对齐会在后续阶段返工。宁可多花一天定死，不要边写边改。
