# create_text.ps1
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

# スクリプト配置先（なければカレントディレクトリ）へ移動
$root = if ($PSScriptRoot) { $PSScriptRoot } else { (Get-Location).Path }
Set-Location -LiteralPath $root

$outLines = New-Object System.Collections.Generic.List[string]
$outLines.Add("=== DIRECTORY TREE ===")

# 深さ3まで走査（target / .git を除外）
$allItems = Get-ChildItem -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue |
    Where-Object {
        $rel = $_.FullName.Substring($root.Length).TrimStart('\', '/')
        $depth = ($rel -split '[\\/]').Count
        $depth -le 3 -and
        $rel -notmatch '(^|[\\/])(target|\.git)([\\/]|$)'
    } |
    Sort-Object FullName

$outLines.Add(".")
foreach ($item in $allItems) {
    $rel = $item.FullName.Substring($root.Length).TrimStart('\', '/') -replace '\\', '/'
    $outLines.Add("./$rel")
}
$outLines.Add("")

# 対象ファイルを結合
$targets = @("Cargo.toml", "config.toml", "config.toml.example", "readme.md", "prompts", "src")
$files = New-Object System.Collections.Generic.List[System.IO.FileInfo]

foreach ($t in $targets) {
    $p = Join-Path -Path $root -ChildPath $t
    if (Test-Path -LiteralPath $p -PathType Leaf) {
        $files.Add((Get-Item -LiteralPath $p))
    } elseif (Test-Path -LiteralPath $p -PathType Container) {
        Get-ChildItem -LiteralPath $p -Recurse -File -ErrorAction SilentlyContinue |
            ForEach-Object { $files.Add($_) }
    }
}

$sortedFiles = $files | Sort-Object { $_.FullName.Substring($root.Length).TrimStart('\', '/') -replace '\\', '/' }

foreach ($f in $sortedFiles) {
    $rel = $f.FullName.Substring($root.Length).TrimStart('\', '/') -replace '\\', '/'
    $outLines.Add("========================================")
    $outLines.Add("FILE: $rel")
    $outLines.Add("========================================")
    $content = [System.IO.File]::ReadAllText($f.FullName, [System.Text.Encoding]::UTF8)
    $outLines.Add($content.TrimEnd("`r", "`n"))
    $outLines.Add("")
}

$outPath = Join-Path -Path $root -ChildPath "project_bundle.txt"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($outPath, ([string]::Join("`n", $outLines) + "`n"), $utf8NoBom)

Write-Host "作成しました: $outPath" -ForegroundColor Green