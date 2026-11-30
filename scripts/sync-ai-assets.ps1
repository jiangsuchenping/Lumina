<#
.SYNOPSIS
    将 .ai/skills 单一资产源分发到各 AI 工具的技能目录（Windows junction）。

.DESCRIPTION
    幂等：目标已正确指向源时直接跳过。
    安全：目标若是普通目录（可能含用户数据），脚本绝不删除或覆盖，报错退出并要求人工处理。
    只操作链接本身，不会触碰 .ai/skills 里的任何文件。

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/sync-ai-assets.ps1
    powershell -ExecutionPolicy Bypass -File scripts/sync-ai-assets.ps1 -DryRun
#>
param(
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$source = Join-Path $repoRoot '.ai\skills'

if (-not (Test-Path -LiteralPath $source -PathType Container)) {
    Write-Error "资产源不存在：$source"
    exit 1
}

# 统一成不带尾部反斜杠的绝对路径，避免比较时出现假差异
$sourceFull = (Get-Item -LiteralPath $source).FullName.TrimEnd('\')

$targets = @('.workbuddy\skills', '.claude\skills', '.agents\skills')

foreach ($rel in $targets) {
    $dst = Join-Path $repoRoot $rel

    if (Test-Path -LiteralPath $dst) {
        $item = Get-Item -LiteralPath $dst -Force

        if ($item.LinkType -in @('Junction', 'SymbolicLink')) {
            $cur = $item.Target | Select-Object -First 1
            if ($cur) { $cur = ([System.IO.Path]::GetFullPath($cur)).TrimEnd('\') }

            if ($cur -eq $sourceFull) {
                Write-Host "[跳过] $rel 已指向资产源"
                continue
            }

            Write-Warning "[替换] $rel 当前指向 $cur，改为 $sourceFull"
            if ($DryRun) { continue }
            # DirectoryInfo.Delete() 只删除链接本身，不删除目标目录内容
            $item.Delete()
        }
        else {
            Write-Error "[冲突] $rel 是普通目录，可能含有数据。脚本不会删除或覆盖，请先人工备份并处理该目录后重试。"
            exit 1
        }
    }
    else {
        Write-Host "[创建] $rel -> $sourceFull"
        if ($DryRun) { continue }
        $parent = Split-Path -Parent $dst
        if (-not (Test-Path -LiteralPath $parent)) {
            New-Item -ItemType Directory -Path $parent -Force | Out-Null
        }
    }

    New-Item -ItemType Junction -Path $dst -Target $sourceFull | Out-Null
    Write-Host "[完成] $rel"
}

Write-Host ""
Write-Host "同步结束。注意：新增或改动技能后需重开 AI 会话，元数据才会重新注入。"
