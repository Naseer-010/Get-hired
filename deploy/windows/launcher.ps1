param(
    [string]$LauncherPath,
    [string]$Mode = 'menu',
    [string]$InstallRoot,
    [switch]$LibraryOnly
)
# Windows PowerShell 5.1 compatible. The distributable CMD embeds this script and source ZIP.
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
$script:BundleHash = '@@BUNDLE_SHA256@@'
$script:SourceVersion = '@@SOURCE_VERSION@@'
$script:Utf8 = New-Object System.Text.UTF8Encoding($false)
if (-not $InstallRoot) { $InstallRoot = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'GetHired' }
$script:Root = [IO.Path]::GetFullPath($InstallRoot)
$script:SettingsFile = Join-Path $script:Root 'launcher-settings.json'
$script:ConfigFile = Join-Path $script:Root 'config.toml'
$script:CandidateFile = Join-Path $script:Root 'profile.json'
$script:SecretFile = Join-Path $script:Root 'secrets.dpapi'
$script:Binary = Join-Path $script:Root 'bin\get-hired.exe'
$script:InstalledLauncher = Join-Path $script:Root 'Get-Hired-Windows.cmd'
$script:Settings = $null

function Write-AtomicText([string]$Path, [string]$Content) {
    $directory = [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($Path))
    [IO.Directory]::CreateDirectory($directory) | Out-Null
    $temporary = $Path + '.' + [guid]::NewGuid().ToString('N') + '.tmp'
    try {
        [IO.File]::WriteAllText($temporary, $Content, $script:Utf8)
        if ([IO.File]::Exists($Path)) { [IO.File]::Replace($temporary, $Path, [NullString]::Value) }
        else { [IO.File]::Move($temporary, $Path) }
    } finally { if ([IO.File]::Exists($temporary)) { [IO.File]::Delete($temporary) } }
}
function ConvertTo-TomlValue($Value) {
    if ($Value -is [bool]) { return $Value.ToString().ToLowerInvariant() }
    if ($Value -is [string]) { return (ConvertTo-Json -InputObject $Value -Compress) }
    if ($Value -is [array]) {
        $items = @($Value | ForEach-Object { ConvertTo-TomlValue $_ })
        return '[' + ($items -join ', ') + ']'
    }
    if ($Value -is [ValueType]) { return [Convert]::ToString($Value, [Globalization.CultureInfo]::InvariantCulture) }
    throw 'Unsupported TOML value'
}
function Set-TomlValue([string]$Text, [string]$Section, [string]$Key, $Value) {
    $line = $Key + ' = ' + (ConvertTo-TomlValue $Value)
    $sectionPattern = '(?ms)^[ \t]*\[' + [regex]::Escape($Section) + '\][ \t]*(?:#[^\r\n]*)?(?:\r?\n|\z)(?<body>.*?)(?=^[ \t]*\[|\z)'
    if (-not $Section) { $sectionPattern = '(?ms)\A(?<body>.*?)(?=^[ \t]*\[|\z)' }
    $match = [regex]::Match($Text, $sectionPattern)
    if (-not $match.Success) { return $Text.TrimEnd() + "`r`n`r`n[$Section]`r`n$line`r`n" }
    $body = $match.Groups['body']
    $pattern = '(?m)^[ \t]*' + [regex]::Escape($Key) + '[ \t]*=.*$'
    if ([regex]::IsMatch($body.Value, $pattern)) {
        $updated = [regex]::Replace($body.Value, $pattern, [System.Text.RegularExpressions.MatchEvaluator]{ param($m) $line })
    } else { $updated = $body.Value.TrimEnd() + "`r`n$line`r`n`r`n" }
    return $Text.Substring(0, $body.Index) + $updated + $Text.Substring($body.Index + $body.Length)
}
function Update-ConfigValue([string]$Section, [string]$Key, $Value) {
    $text = [IO.File]::ReadAllText($script:ConfigFile)
    Write-AtomicText $script:ConfigFile (Set-TomlValue $text $Section $Key $Value)
}
function Read-Answer([string]$Label, [string]$Default = '', [switch]$Required) {
    $suffix = if ($Default) { " [$Default]" } else { '' }
    while ($true) {
        $answer = Read-Host ($Label + $suffix)
        if (-not $answer.Trim()) { $answer = $Default }
        if (-not $Required -or $answer.Trim()) { return $answer.Trim() }
        Write-Host 'Please enter a value.' -ForegroundColor Yellow
    }
}
function Read-Yes([string]$Label, [bool]$Default = $false) {
    $answer = Read-Answer ($Label + ' (y/n)') $(if ($Default) { 'y' } else { 'n' })
    return $answer -match '^(?i)y(es)?$'
}
function Read-List([string]$Label, $Default = @()) {
    $text = Read-Answer ($Label + ' (comma-separated; - clears)') (@($Default) -join ', ')
    if ($text -eq '-' -or -not $text) { return ,@() }
    return ,@($text.Split(',') | ForEach-Object { $_.Trim() } | Where-Object { $_ })
}
function Read-Number([string]$Label, [int]$Default, [int]$Min, [int]$Max) {
    while ($true) {
        $value = Read-Answer $Label ([string]$Default)
        $parsed = 0
        if ([int]::TryParse($value, [ref]$parsed) -and $parsed -ge $Min -and $parsed -le $Max) { return $parsed }
        Write-Host "Enter a number between $Min and $Max." -ForegroundColor Yellow
    }
}
function New-Settings {
    return [pscustomobject]@{
        Version = 1; ScoringModel = 'qwen2.5:14b-instruct'; DraftingModel = 'qwen2.5:14b-instruct'
        EmbeddingModel = 'qwen3-embedding:0.6b'; ContextTokens = 16384; TimeoutSeconds = 300
        BrowserEnabled = $true; SourceHash = ''; LastProfileHash = ''; NodeReady = $false
        SetupComplete = $false; GithubUsername = ''
    }
}
function Load-Settings {
    $settings = New-Settings
    if (Test-Path -LiteralPath $script:SettingsFile) {
        $saved = [IO.File]::ReadAllText($script:SettingsFile) | ConvertFrom-Json
        foreach ($property in $saved.PSObject.Properties) {
            if ($settings.PSObject.Properties.Name -contains $property.Name) { $settings.($property.Name) = $property.Value }
        }
    }
    return $settings
}
function Save-Settings { Write-AtomicText $script:SettingsFile ($script:Settings | ConvertTo-Json -Depth 20) }
function Invoke-Native([string]$Command, [string[]]$Arguments) {
    $savedPreference = $ErrorActionPreference
    try { $ErrorActionPreference = 'Continue'; & $Command @Arguments | Out-Host; $code = $LASTEXITCODE }
    finally { $ErrorActionPreference = $savedPreference }
    if ($code -ne 0) { throw "Command failed (exit $code): $Command. Correct the error above and run this launcher again." }
}
function Refresh-Path {
    $paths = @(
        [Environment]::GetEnvironmentVariable('Path', 'Machine'),
        [Environment]::GetEnvironmentVariable('Path', 'User'), $env:Path,
        (Join-Path $env:USERPROFILE '.cargo\bin'),
        (Join-Path $env:LOCALAPPDATA 'Programs\Ollama'),
        (Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps'),
        (Join-Path $env:ProgramFiles 'nodejs')
    ) | Where-Object { $_ }
    $env:Path = $paths -join ';'
}
function Find-Executable([string[]]$Names) {
    foreach ($name in $Names) {
        $command = Get-Command $name -ErrorAction SilentlyContinue
        if ($command) { return $command.Source }
    }
    return $null
}
function Ensure-Winget {
    $found = Find-Executable @('winget.exe')
    if ($found) { return $found }
    Write-Host 'Registering/installing Microsoft Windows Package Manager for this user...' -ForegroundColor Cyan
    try { Add-AppxPackage -RegisterByFamilyName -MainPackage Microsoft.DesktopAppInstaller_8wekyb3d8bbwe -ErrorAction Stop } catch { }
    Refresh-Path
    $found = Find-Executable @('winget.exe')
    if ($found) { return $found }
    try {
        Install-PackageProvider -Name NuGet -Scope CurrentUser -Force | Out-Host
        Install-Module -Name Microsoft.WinGet.Client -Scope CurrentUser -Force -Repository PSGallery | Out-Host
        Import-Module Microsoft.WinGet.Client -ErrorAction Stop
        Repair-WinGetPackageManager | Out-Host
    } catch { throw 'Automatic WinGet setup failed. Install Microsoft App Installer from Microsoft Store, then run this same file again.' }
    Refresh-Path
    $found = Find-Executable @('winget.exe')
    if (-not $found) { throw 'WinGet is not available yet. Restart Windows or install Microsoft App Installer, then retry this file.' }
    return $found
}
function Install-WingetPackage([string]$Id, [string]$Override = '') {
    if ($Mode -eq 'background') { throw 'A dependency is missing. Run Get-Hired-Windows.cmd interactively to finish installation.' }
    $winget = Ensure-Winget
    Write-Host "Installing $Id. Windows may request installation permission." -ForegroundColor Cyan
    $arguments = @('install', '--id', $Id, '--exact', '--source', 'winget', '--accept-source-agreements', '--accept-package-agreements')
    if ($Override) { $arguments += @('--override', $Override) } else { $arguments += '--silent' }
    $savedPreference = $ErrorActionPreference
    try { $ErrorActionPreference = 'Continue'; & $winget @arguments | Out-Host; $code = $LASTEXITCODE }
    finally { $ErrorActionPreference = $savedPreference }
    if ($code -in @(3010, 1641, -1978334967, -1978334966, -1978334965)) { throw 'Windows requires a restart to finish installation. Restart Windows, then run this same file again; saved setup is retained.' }
    if ($code -ne 0 -and $code -ne -1978335189) { throw "winget could not install $Id (exit $code). Resolve the installer message above, then retry." }
    Refresh-Path
}
function Import-MsvcEnvironment {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $installation = ''
    if (Test-Path -LiteralPath $vswhere) {
        $installation = @(& $vswhere -latest -products '*' -version '[17.0,)' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath) | Select-Object -First 1
    }
    if (-not $installation) {
        Install-WingetPackage 'Microsoft.VisualStudio.2022.BuildTools' '--wait --passive --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
        if (Test-Path -LiteralPath $vswhere) { $installation = @(& $vswhere -latest -products '*' -version '[17.0,)' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath) | Select-Object -First 1 }
    }
    if (-not $installation) { throw 'Visual Studio C++ tools are not ready. Restart Windows and run this launcher again.' }
    $batch = Join-Path $installation 'VC\Auxiliary\Build\vcvars64.bat'
    $lines = & $env:ComSpec /d /c ('call "' + $batch + '" >nul && set')
    if ($LASTEXITCODE -ne 0) { throw 'C++ compiler/Windows SDK setup failed. Install the Desktop development with C++ workload in Visual Studio Installer.' }
    foreach ($line in $lines) {
        if ($line -match '^([^=]+)=(.*)$') { [Environment]::SetEnvironmentVariable($Matches[1], $Matches[2], 'Process') }
    }
}
function Get-BundledSource([string]$File) {
    $raw = [IO.File]::ReadAllText($File)
    $parts = $raw -split '(?m)^#==GET_HIRED_SOURCE_ZIP==\r?$', 2
    if ($parts.Count -ne 2) { throw 'This launcher is incomplete. Download the complete Get-Hired-Windows.cmd file.' }
    $bytes = [Convert]::FromBase64String(($parts[1] -replace '\s', ''))
    $hasher = [Security.Cryptography.SHA256]::Create()
    try { $hash = ([BitConverter]::ToString($hasher.ComputeHash($bytes))).Replace('-', '').ToLowerInvariant() }
    finally { $hasher.Dispose() }
    if ($hash -ne $script:BundleHash) { throw 'The embedded source checksum does not match. Download the launcher again.' }
    return ,$bytes
}
function Expand-BundledSource {
    $destination = Join-Path $script:Root ('sources\' + $script:BundleHash.Substring(0, 16))
    if ((Test-Path -LiteralPath (Join-Path $destination '.bundle-complete')) -and (Test-Path -LiteralPath (Join-Path $destination 'Cargo.lock')) -and (Test-Path -LiteralPath (Join-Path $destination 'sidecar\playwright\index.mjs'))) { return $destination }
    if (Test-Path -LiteralPath $destination) { Remove-Item -LiteralPath $destination -Recurse -Force }
    $bytes = Get-BundledSource $LauncherPath
    $archive = Join-Path $script:Root 'source.zip'
    [IO.File]::WriteAllBytes($archive, $bytes)
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Directory]::CreateDirectory($destination) | Out-Null
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $prefix = [IO.Path]::GetFullPath($destination).TrimEnd('\') + [IO.Path]::DirectorySeparatorChar
        foreach ($entry in $zip.Entries) {
            $target = [IO.Path]::GetFullPath((Join-Path $destination $entry.FullName))
            if (-not $target.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) { throw 'Invalid embedded ZIP path.' }
        }
    } finally { $zip.Dispose() }
    [IO.Compression.ZipFile]::ExtractToDirectory($archive, $destination)
    [IO.File]::Delete($archive)
    Write-AtomicText (Join-Path $destination '.bundle-complete') $script:BundleHash
    return $destination
}
function Ensure-AgentBinary {
    if ((Test-Path -LiteralPath $script:Binary) -and $script:Settings.SourceHash -eq $script:BundleHash) {
        return (Expand-BundledSource)
    }
    if ($Mode -eq 'background') { throw 'The application needs installation or rebuilding. Run Get-Hired-Windows.cmd interactively first.' }
    Stop-Agent
    $source = Expand-BundledSource
    Write-Host 'Building the bundled Rust application. First setup downloads the compiler and C++ tools if needed.' -ForegroundColor Cyan
    Import-MsvcEnvironment
    Refresh-Path
    $rustup = Find-Executable @('rustup.exe')
    if (-not $rustup) {
        $installer = Join-Path $script:Root 'rustup-init.exe'
        Invoke-WebRequest -UseBasicParsing -Uri 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe' -OutFile $installer
        Invoke-Native $installer @('-y', '--profile', 'minimal', '--default-host', 'x86_64-pc-windows-msvc', '--default-toolchain', 'stable', '--no-modify-path')
        Refresh-Path
        $rustup = Find-Executable @('rustup.exe')
    }
    if (-not $rustup) { throw 'Rust installation did not complete.' }
    Invoke-Native $rustup @('toolchain', 'install', 'stable-x86_64-pc-windows-msvc', '--profile', 'minimal')
    $cargo = Find-Executable @('cargo.exe')
    $target = Join-Path $script:Root 'build-cache'
    Push-Location $source
    try { Invoke-Native $cargo @('+stable-x86_64-pc-windows-msvc', 'build', '--release', '--locked', '--bin', 'get-hired', '--target', 'x86_64-pc-windows-msvc', '--target-dir', $target) }
    finally { Pop-Location }
    [IO.Directory]::CreateDirectory((Split-Path $script:Binary)) | Out-Null
    Copy-Item -LiteralPath (Join-Path $target 'x86_64-pc-windows-msvc\release\get-hired.exe') -Destination $script:Binary -Force
    $script:Settings.SourceHash = $script:BundleHash
    $script:Settings.NodeReady = $false
    Save-Settings
    return $source
}
function Ensure-Browser([string]$Source) {
    if (-not $script:Settings.BrowserEnabled) { return }
    $node = Find-Executable @('node.exe')
    if ($node) {
        $version = & $node --version
        if ([int](($version.TrimStart('v') -split '\.')[0]) -lt 20) { $node = $null }
    }
    if (-not $node) { Install-WingetPackage 'OpenJS.NodeJS.LTS' }
    if (-not (Find-Executable @('node.exe'))) { throw 'Node.js installation did not complete.' }
    $env:PLAYWRIGHT_BROWSERS_PATH = Join-Path $script:Root 'browsers'
    if (-not $script:Settings.NodeReady -or -not (Test-Path -LiteralPath (Join-Path $Source 'sidecar\playwright\node_modules\playwright'))) {
        Push-Location (Join-Path $Source 'sidecar\playwright')
        try {
            Invoke-Native (Find-Executable @('npm.cmd')) @('ci', '--no-audit', '--no-fund')
        } finally { Pop-Location }
    }
    Push-Location (Join-Path $Source 'sidecar\playwright')
    try { Invoke-Native (Find-Executable @('npx.cmd')) @('--no-install', 'playwright', 'install', 'chromium') }
    finally { Pop-Location }
    $script:Settings.NodeReady = $true
    Save-Settings
}
function Test-Ollama {
    try { $null = Invoke-RestMethod -Uri 'http://127.0.0.1:11434/api/version' -TimeoutSec 3; return $true }
    catch { return $false }
}
function Ensure-Ollama {
    Refresh-Path
    $ollama = Find-Executable @('ollama.exe')
    if (-not $ollama) { Install-WingetPackage 'Ollama.Ollama'; $ollama = Find-Executable @('ollama.exe') }
    if (-not $ollama) { throw 'Ollama was not found after installation. Restart the launcher.' }
    # Applied when this launcher starts a server. Existing tray servers retain their own settings.
    $env:OLLAMA_HOST = '127.0.0.1:11434'
    $env:OLLAMA_NUM_PARALLEL = '1'
    $env:OLLAMA_MAX_LOADED_MODELS = '1'
    $env:OLLAMA_CONTEXT_LENGTH = [string]$script:Settings.ContextTokens
    if (-not (Test-Ollama)) {
        $logs = Join-Path $script:Root 'logs'
        [IO.Directory]::CreateDirectory($logs) | Out-Null
        Start-Process -FilePath $ollama -ArgumentList 'serve' -WindowStyle Hidden -RedirectStandardOutput (Join-Path $logs 'ollama.stdout.log') -RedirectStandardError (Join-Path $logs 'ollama.stderr.log') | Out-Null
        $deadline = [DateTime]::UtcNow.AddSeconds(90)
        while (-not (Test-Ollama)) {
            if ([DateTime]::UtcNow -gt $deadline) { throw 'Ollama did not start. See the Ollama log files in the logs folder.' }
            Start-Sleep -Seconds 1
        }
    }
    return $ollama
}
function Normalize-Model([string]$Name) {
    $name = $Name.Trim()
    if (-not $name -or $name -notmatch '^[A-Za-z0-9][A-Za-z0-9._/:@-]*$') { throw 'Use a valid local Ollama model tag, for example qwen2.5:14b-instruct.' }
    if ($name -match '(?i)(^|[:/-])cloud($|[:/-])') { throw 'Choose a local model tag; cloud models are not part of this local setup.' }
    $last = ($name -split '/')[-1]
    if ($last -notmatch ':') { $name += ':latest' }
    return $name
}
function Ensure-Model([string]$Ollama, [string]$Name) {
    $tag = Normalize-Model $Name
    $available = @((Invoke-RestMethod -Uri 'http://127.0.0.1:11434/api/tags' -TimeoutSec 10).models | ForEach-Object { $_.name })
    if ($available -notcontains $tag) {
        Write-Host "Pulling missing model $tag ..." -ForegroundColor Cyan
        Invoke-Native $Ollama @('pull', $tag)
    } else { Write-Host "Model already available: $tag" -ForegroundColor DarkGreen }
    return $tag
}
function Role-Alias([string]$Role) {
    if ((Normalize-Model $script:Settings.ScoringModel) -eq (Normalize-Model $script:Settings.DraftingModel)) { return 'get-hired-chat:latest' }
    return 'get-hired-' + $Role + ':latest'
}
function Set-LocalModelEnvironment {
    # Explicit local routing wins over unrelated global GET_HIRED provider settings.
    foreach ($role in @('SCORING', 'DRAFTING', 'EMBEDDING')) {
        $prefix = 'GET_HIRED__' + $role + '_LLM__'
        [Environment]::SetEnvironmentVariable($prefix + 'PROVIDER', 'ollama', 'Process')
        [Environment]::SetEnvironmentVariable($prefix + 'BASE_URL', 'http://127.0.0.1:11434/v1', 'Process')
        [Environment]::SetEnvironmentVariable($prefix + 'API_KEY', 'ollama', 'Process')
        $model = if ($role -eq 'EMBEDDING') { Normalize-Model $script:Settings.EmbeddingModel } else { Role-Alias $role.ToLowerInvariant() }
        [Environment]::SetEnvironmentVariable($prefix + 'MODEL', $model, 'Process')
    }
}
function Prepare-Models {
    $ollama = Ensure-Ollama
    $tags = @($script:Settings.ScoringModel, $script:Settings.DraftingModel, $script:Settings.EmbeddingModel) | Select-Object -Unique
    foreach ($tag in $tags) { $null = Ensure-Model $ollama $tag }
    # Model-specific num_ctx works even when the pre-existing tray server uses another default.
    $created = @{}
    $available = @((Invoke-RestMethod -Uri 'http://127.0.0.1:11434/api/tags' -TimeoutSec 10).models | ForEach-Object { $_.name })
    foreach ($role in @('scoring', 'drafting')) {
        $base = if ($role -eq 'scoring') { $script:Settings.ScoringModel } else { $script:Settings.DraftingModel }
        $alias = Role-Alias $role
        if ($created.ContainsKey($alias)) { continue }
        $created[$alias] = $true
        $modelFile = Join-Path $script:Root ('Modelfile.' + $role)
        $content = "FROM " + (Normalize-Model $base) + "`r`nPARAMETER num_ctx " + $script:Settings.ContextTokens + "`r`n"
        if (($available -notcontains $alias) -or -not (Test-Path -LiteralPath $modelFile) -or ([IO.File]::ReadAllText($modelFile) -ne $content)) {
            Write-AtomicText $modelFile $content
            Invoke-Native $ollama @('create', $alias, '-f', $modelFile)
        }
    }
}
function Apply-Models {
    foreach ($role in @('scoring', 'drafting')) {
        $section = $role + '_llm'
        Update-ConfigValue $section 'provider' 'ollama'
        Update-ConfigValue $section 'model' (Role-Alias $role)
        Update-ConfigValue $section 'base_url' 'http://127.0.0.1:11434/v1'
        Update-ConfigValue $section 'api_key' 'ollama'
        Update-ConfigValue $section 'role' $role
        Update-ConfigValue $section 'context_window' $script:Settings.ContextTokens
        Update-ConfigValue $section 'max_tokens' $(if ($role -eq 'scoring') { 1024 } else { 2048 })
        Update-ConfigValue $section 'temperature' $(if ($role -eq 'scoring') { 0.2 } else { 0.4 })
        Update-ConfigValue $section 'timeout_seconds' $script:Settings.TimeoutSeconds
        Update-ConfigValue $section 'supports_structured_output' $true
    }
    Update-ConfigValue 'embedding_llm' 'provider' 'ollama'
    Update-ConfigValue 'embedding_llm' 'base_url' 'http://127.0.0.1:11434/v1'
    Update-ConfigValue 'embedding_llm' 'api_key' 'ollama'
    Update-ConfigValue 'embedding_llm' 'model' (Normalize-Model $script:Settings.EmbeddingModel)
    Update-ConfigValue 'embedding_llm' 'role' 'embedding'
    Update-ConfigValue 'embedding_llm' 'max_tokens' 0
    Update-ConfigValue 'embedding_llm' 'context_window' 8192
    Update-ConfigValue 'embedding_llm' 'timeout_seconds' $script:Settings.TimeoutSeconds
}
function Read-ModelSettings {
    Write-Host 'Recommended for 16 GB VRAM: one qwen2.5:14b-instruct chat model (9.0 GB), plus qwen3-embedding:0.6b (639 MB).'
    Write-Host 'For a faster/lighter option choose qwen2.5:7b-instruct (4.7 GB). Custom local Ollama tags are supported.'
    $script:Settings.ScoringModel = Normalize-Model (Read-Answer 'Scoring/research model' $script:Settings.ScoringModel -Required)
    $script:Settings.DraftingModel = Normalize-Model (Read-Answer 'Drafting/verification/chat model' $script:Settings.DraftingModel -Required)
    $script:Settings.EmbeddingModel = Normalize-Model (Read-Answer 'Embedding model' $script:Settings.EmbeddingModel -Required)
    $script:Settings.ContextTokens = Read-Number 'Chat context tokens (16384 is a conservative starting point for this GPU)' $script:Settings.ContextTokens 4096 32768
    $script:Settings.TimeoutSeconds = Read-Number 'Inference timeout in seconds' $script:Settings.TimeoutSeconds 60 1800
    Save-Settings
}
function Initialize-Config([string]$Source) {
    if (-not (Test-Path -LiteralPath $script:ConfigFile)) { Invoke-Native $script:Binary @('config', 'generate', '-o', $script:ConfigFile) }
    Update-ConfigValue '' 'database_path' (Join-Path $script:Root 'data\get-hired.db')
    Update-ConfigValue '' 'data_dir' (Join-Path $script:Root 'data')
    Update-ConfigValue '' 'profile_path' $script:CandidateFile
    Update-ConfigValue 'apply' 'enabled' ([bool]$script:Settings.BrowserEnabled)
    Update-ConfigValue 'apply' 'headless' $true
    Update-ConfigValue 'apply' 'sidecar_script' (Join-Path $Source 'sidecar\playwright\index.mjs')
    Update-ConfigValue 'apply' 'screenshots_dir' (Join-Path $script:Root 'data\screenshots')
    Apply-Models
}
function Read-Candidate {
    if (Test-Path -LiteralPath $script:CandidateFile) {
        Write-Host "Existing profile: $script:CandidateFile"
        if (-not (Read-Yes 'Replace your profile with the guided profile form?')) { return }
    }
    $candidate = [pscustomobject]@{
        name = (Read-Answer 'Your full name' '' -Required)
        email = (Read-Answer 'Your email' '' -Required)
        phone = (Read-Answer 'Phone (optional)')
        location = (Read-Answer 'Location / country')
        headline = (Read-Answer 'Professional headline')
        summary = (Read-Answer 'Short summary of your experience')
        github = (Read-Answer 'GitHub username or profile URL (optional)')
        linkedin = (Read-Answer 'LinkedIn profile URL (optional)')
        twitter = (Read-Answer 'X/Twitter profile URL (optional)')
        website = (Read-Answer 'Portfolio URL (optional)')
        resume_path = $null; skills = (Read-List 'Skills'); experiences = @(); projects = @(); education = @()
        preferences = [pscustomobject]@{
            roles = (Read-List 'Target job titles'); locations = (Read-List 'Target locations')
            remote_only = (Read-Yes 'Remote-only jobs?'); interests = (Read-List 'Industries / interests')
            preferred_stages = (Read-List 'Preferred company stages (optional)')
            excluded_companies = (Read-List 'Excluded companies (optional)')
        }
    }
    if ($candidate.email -notmatch '^[^\s@]+@[^\s@]+\.[^\s@]+$') { throw 'Please use a valid email address. Re-run profile setup to correct it.' }
    $resume = Read-Answer 'Resume PDF/DOCX upload path (optional; leave blank if none)'
    if ($resume) {
        if (-not (Test-Path -LiteralPath $resume -PathType Leaf)) { throw "Resume file does not exist: $resume" }
        $candidate.resume_path = [IO.Path]::GetFullPath($resume)
    }
    while (Read-Yes 'Add a work experience?') {
        $candidate.experiences += [pscustomobject]@{
            title = (Read-Answer 'Role title' '' -Required); company = (Read-Answer 'Company' '' -Required)
            start_date = (Read-Answer 'Start date (YYYY-MM)'); end_date = (Read-Answer 'End date (blank if current)')
            description = (Read-Answer 'What did you do?'); highlights = (Read-List 'Achievements / measurable results')
        }
    }
    while (Read-Yes 'Add a project?') {
        $candidate.projects += [pscustomobject]@{
            name = (Read-Answer 'Project name' '' -Required); description = (Read-Answer 'What does it do?')
            url = (Read-Answer 'Demo / project URL'); repo = (Read-Answer 'Repository URL')
            tech_stack = (Read-List 'Technologies'); highlights = (Read-List 'Your contributions / measured results')
        }
    }
    while (Read-Yes 'Add an education entry?') {
        $candidate.education += [pscustomobject]@{
            institution = (Read-Answer 'Institution' '' -Required); degree = (Read-Answer 'Degree' '' -Required)
            field = (Read-Answer 'Field of study' '' -Required); start_date = (Read-Answer 'Start date')
            end_date = (Read-Answer 'End date'); gpa = $null
        }
    }
    Write-AtomicText $script:CandidateFile ($candidate | ConvertTo-Json -Depth 20)
}
function Read-AgentPreferences {
    foreach ($source in @('greenhouse', 'lever', 'ashby', 'workable')) {
        $key = @{ greenhouse = 'greenhouse_boards'; lever = 'lever_companies'; ashby = 'ashby_boards'; workable = 'workable_accounts' }[$source]
        $values = Read-List ($source + ' company/board slugs (optional)')
        Update-ConfigValue 'sources' $key $values
    }
    Update-ConfigValue 'sources' 'rss_feeds' (Read-List 'RSS/Atom job-feed URLs (optional)')
    Update-ConfigValue 'sources' 'keywords' (Read-List 'Discovery keywords (optional; blank searches all)')
    Update-ConfigValue 'sources' 'yc_enabled' (Read-Yes 'Include YC company directory?' $true)
    Update-ConfigValue 'sources' 'hn_enabled' (Read-Yes 'Include Hacker News hiring posts?' $true)
    Update-ConfigValue 'sources' 'remotive_enabled' (Read-Yes 'Include Remotive remote listings?' $true)
    Update-ConfigValue 'schedule' 'max_per_source' (Read-Number 'Jobs per source/pass' 15 1 100)
    $hours = Read-Number 'Search every how many hours? (UTC schedule)' 6 1 23
    Update-ConfigValue 'schedule' 'discover_cron' ("0 0 */$hours * * *")
    Update-ConfigValue 'safety' 'daily_email_cap' (Read-Number 'Daily email cap' 10 0 100)
    Update-ConfigValue 'safety' 'daily_application_cap' (Read-Number 'Daily application cap' 10 0 100)
    Update-ConfigValue 'safety' 'max_followups' (Read-Number 'Maximum follow-ups per contact' 2 0 5)
    $threshold = Read-Number 'Minimum matching score, as a percentage' 70 0 100
    Update-ConfigValue 'safety' 'min_score_threshold' ($threshold / 100.0)
    Update-ConfigValue 'monitoring' 'learning_enabled' (Read-Yes 'Learn from your choices and draft edits?' $true)
    $user = Read-Answer 'GitHub username to monitor (optional)'
    Update-ConfigValue 'monitoring' 'github_enabled' ([bool]$user)
    if ($user) {
        Update-ConfigValue 'monitoring' 'github_username' $user
        Update-ConfigValue 'monitoring' 'github_content_enabled' $true
        Update-ConfigValue 'monitoring' 'github_history_enabled' $true
        Update-ConfigValue 'monitoring' 'github_private_enabled' (Read-Yes 'Explicitly include private GitHub activity authorized by your token?')
    }
    Update-ConfigValue 'monitoring' 'resume_paths' @($script:CandidateFile)
}
function Read-Secrets {
    $values = @{}
    if (Test-Path -LiteralPath $script:SecretFile) {
        $encrypted = [IO.File]::ReadAllText($script:SecretFile) | ConvertTo-SecureString
        $pointer = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($encrypted)
        try { $valuesObject = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($pointer) | ConvertFrom-Json }
        finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($pointer) }
        foreach ($property in $valuesObject.PSObject.Properties) { $values[$property.Name] = [string]$property.Value }
    }
    return $values
}
function Save-Secrets($Values) {
    $json = ConvertTo-Json -InputObject $Values -Compress
    $secure = ConvertTo-SecureString -String $json -AsPlainText -Force
    Write-AtomicText $script:SecretFile (ConvertFrom-SecureString -SecureString $secure)
}
function Ask-Secret([string]$Label) {
    $secure = Read-Host $Label -AsSecureString
    $pointer = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secure)
    try { $value = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($pointer) }
    finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($pointer) }
    if (-not $value.Trim()) { throw 'A credential value is required when configuring an integration.' }
    return $value
}
function Load-SecretEnvironment {
    $secrets = Read-Secrets
    foreach ($key in $secrets.Keys) { [Environment]::SetEnvironmentVariable($key, $secrets[$key], 'Process') }
}
function Configure-Integrations {
    $secrets = Read-Secrets
    if (Read-Yes 'Configure Telegram approval notifications?') {
        $secrets['GET_HIRED__TELEGRAM__BOT_TOKEN'] = Ask-Secret 'Telegram bot token (input hidden)'
        $chat = Read-Answer 'Telegram chat ID (numeric, may be negative)' '' -Required
        $number = 0L
        if (-not [long]::TryParse($chat, [ref]$number)) { throw 'Telegram chat ID must be an integer.' }
        Update-ConfigValue 'telegram' 'enabled' $true
        Update-ConfigValue 'telegram' 'chat_id' $number
    }
    if (Read-Yes 'Set or replace a GitHub read token?') { $secrets['GITHUB_TOKEN'] = Ask-Secret 'GitHub token (input hidden)' }
    if (Read-Yes 'Configure Gmail OAuth sending and reply tracking?') {
        $secrets['GET_HIRED__GMAIL__CLIENT_ID'] = Read-Answer 'Google Desktop OAuth client ID' '' -Required
        $secrets['GET_HIRED__GMAIL__CLIENT_SECRET'] = Ask-Secret 'Google OAuth client secret (input hidden)'
        $secrets['GET_HIRED__GMAIL__SENDER_EMAIL'] = Read-Answer 'Gmail sender address' '' -Required
        Update-ConfigValue 'gmail' 'enabled' $true
        Save-Secrets $secrets
        Load-SecretEnvironment
        Write-Host 'Opening the Gmail authorization flow. Complete consent in your browser.' -ForegroundColor Cyan
        try {
            Invoke-Native $script:Binary @('--config', $script:ConfigFile, 'gmail', 'auth')
        } finally {
            # The CLI temporarily writes resolved OAuth settings; move them into DPAPI storage.
            $text = [IO.File]::ReadAllText($script:ConfigFile)
            $section = [regex]::Match($text, '(?ms)^\[gmail\]\r?\n(?<body>.*?)(?=^\[|\z)')
            foreach ($key in @('client_id', 'client_secret', 'sender_email', 'refresh_token')) {
                $match = [regex]::Match($section.Groups['body'].Value, '(?m)^' + $key + '\s*=\s*("(?:[^"\\]|\\.)*")\s*$')
                if ($match.Success) { $secrets['GET_HIRED__GMAIL__' + $key.ToUpperInvariant()] = [string]($match.Groups[1].Value | ConvertFrom-Json) }
            }
            Save-Secrets $secrets
            # Prevent plaintext credentials remaining in the config between launches.
            $text = [regex]::Replace($text, '(?m)^(?:client_secret|refresh_token|bot_token)\s*=.*\r?\n?', '')
            Write-AtomicText $script:ConfigFile $text
        }
    }
    Save-Secrets $secrets
    Load-SecretEnvironment
}
function Ingest-Candidate {
    Load-SecretEnvironment
    $hash = (Get-FileHash -LiteralPath $script:CandidateFile -Algorithm SHA256).Hash
    if ($hash -ne $script:Settings.LastProfileHash) {
        Invoke-Native $script:Binary @('--config', $script:ConfigFile, 'profile', 'ingest', $script:CandidateFile)
        $script:Settings.LastProfileHash = $hash
        Save-Settings
    }
}
function Task-Name {
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    return 'GetHired-' + $sid
}
function Stop-Agent {
    $name = Task-Name
    $task = Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
    if ($task -and $task.State -eq 'Running') { Stop-ScheduledTask -TaskName $name; Start-Sleep -Seconds 2 }
    $marker = Join-Path $script:Root 'agent.pid'
    if (Test-Path -LiteralPath $marker) {
        $childId = 0
        if ([int]::TryParse(([IO.File]::ReadAllText($marker)).Trim(), [ref]$childId)) {
            $process = Get-CimInstance Win32_Process -Filter "ProcessId=$childId" -ErrorAction SilentlyContinue
            if ($process -and $process.ExecutablePath -eq $script:Binary -and $process.CommandLine -match 'serve') {
                Stop-Process -Id $childId -ErrorAction SilentlyContinue
            }
        }
        [IO.File]::Delete($marker)
    }
}
function New-BackgroundCommand([string]$File) {
    $file = $File.Replace("'", "''")
    return '$f=''' + $file + '''; $s=[IO.File]::ReadAllText($f); $p=($s -split ''(?m)^#==GET_HIRED_POWERSHELL==\r?$'',2)[1]; $p=($p -split ''(?m)^#==GET_HIRED_SOURCE_ZIP==\r?$'',2)[0]; & ([scriptblock]::Create($p)) -LauncherPath $f -Mode background'
}
function Enable-Startup {
    Stop-Agent
    $user = [Security.Principal.WindowsIdentity]::GetCurrent().Name
    $command = New-BackgroundCommand $script:InstalledLauncher
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($command))
    $action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument ('-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -EncodedCommand ' + $encoded) -WorkingDirectory $script:Root
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $user
    $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew
    $principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
    Register-ScheduledTask -TaskName (Task-Name) -Action $action -Trigger $trigger -Settings $settings -Principal $principal -Force | Out-Null
    Start-ScheduledTask -TaskName (Task-Name)
    Write-Host 'Background agent enabled now and at sign-in. Keep Windows awake and stay signed in.' -ForegroundColor Green
}
function Run-Background {
    $logs = Join-Path $script:Root 'logs'
    [IO.Directory]::CreateDirectory($logs) | Out-Null
    while ($true) {
        Load-SecretEnvironment
        $env:PLAYWRIGHT_BROWSERS_PATH = Join-Path $script:Root 'browsers'
        $stamp = [DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss')
        $arguments = '--config "' + $script:ConfigFile + '" serve --foreground'
        $child = Start-Process -FilePath $script:Binary -ArgumentList $arguments -WorkingDirectory $script:Root -NoNewWindow -PassThru -RedirectStandardOutput (Join-Path $logs ("agent-$stamp.log")) -RedirectStandardError (Join-Path $logs ("agent-$stamp.err.log"))
        Write-AtomicText (Join-Path $script:Root 'agent.pid') ([string]$child.Id)
        $child.WaitForExit()
        Get-ChildItem -LiteralPath $logs -Filter 'agent-*.log' | Sort-Object LastWriteTime -Descending | Select-Object -Skip 20 | Remove-Item -Force
        Start-Sleep -Seconds 15
    }
}
function Prepare-Runtime {
    Refresh-Path
    $env:GET_HIRED_CONFIG = $script:ConfigFile
    $env:GET_HIRED__DATABASE_PATH = Join-Path $script:Root 'data\get-hired.db'
    $env:GET_HIRED__DATA_DIR = Join-Path $script:Root 'data'
    $env:PLAYWRIGHT_BROWSERS_PATH = Join-Path $script:Root 'browsers'
    Load-SecretEnvironment
    Set-LocalModelEnvironment
    $source = Ensure-AgentBinary
    Ensure-Browser $source
    if (-not (Test-Path -LiteralPath $script:ConfigFile)) { Initialize-Config $source }
    Prepare-Models
    return $source
}
function Run-Setup {
    Stop-Agent
    Read-ModelSettings
    $script:Settings.BrowserEnabled = Read-Yes 'Enable supported ATS browser preparation?' $true
    Save-Settings
    $source = Prepare-Runtime
    Initialize-Config $source
    Read-Candidate
    Read-AgentPreferences
    Configure-Integrations
    Update-ConfigValue '' 'dry_run' $true
    Update-ConfigValue 'safety' 'dry_run' $true
    Ingest-Candidate
    Invoke-Native $script:Binary @('--config', $script:ConfigFile, 'doctor', '--probe-models')
    $script:Settings.SetupComplete = $true
    Save-Settings
    Write-Host 'Setup complete. Dry-run is on; outgoing email and submissions still require human approval.' -ForegroundColor Green
    if (Read-Yes 'Run in the background now and at future Windows sign-ins?' $true) { Enable-Startup }
    else { Unregister-ScheduledTask -TaskName (Task-Name) -Confirm:$false -ErrorAction SilentlyContinue }
}
function Show-Menu {
    while ($true) {
        Write-Host "`nget-hired | $script:SourceVersion" -ForegroundColor Cyan
        Write-Host ('Scoring: ' + $script:Settings.ScoringModel + ' | Drafting: ' + $script:Settings.DraftingModel)
        Write-Host '1 Start background agent / enable sign-in startup'
        Write-Host '2 Run in this window (Ctrl+C stops)'
        Write-Host '3 Change/pull Ollama models'
        Write-Host '4 Edit profile (guided form or open JSON)'
        Write-Host '5 Configure Gmail / Telegram / GitHub credentials'
        Write-Host '6 Status / diagnostics'
        Write-Host '7 Chat / review drafts and applications'
        Write-Host '8 Open configuration and data folder'
        Write-Host 'A Save a reusable application answer (authorization, sponsorship, salary, etc.)'
        Write-Host '9 Stop agent and disable sign-in startup'
        Write-Host 'L Set live delivery or dry-run'
        Write-Host 'S Run the complete setup wizard again'
        Write-Host '0 Exit (background agent keeps running)'
        $choice = (Read-Host 'Choose').Trim().ToUpperInvariant()
        switch ($choice) {
            '0' { return }
            '1' { Stop-Agent; $null = Prepare-Runtime; Ingest-Candidate; Enable-Startup }
            '2' { Stop-Agent; $null = Prepare-Runtime; Ingest-Candidate; Invoke-Native $script:Binary @('--config', $script:ConfigFile, 'serve', '--foreground') }
            '3' {
                Stop-Agent; Read-ModelSettings; $null = Prepare-Runtime; Apply-Models
                $script:Settings.LastProfileHash = ''; Save-Settings; Ingest-Candidate
                Invoke-Native $script:Binary @('--config', $script:ConfigFile, 'doctor', '--probe-models')
                if (Read-Yes 'Start/restart background agent with these models?' $true) { Enable-Startup }
            }
            '4' {
                Stop-Agent
                if (Read-Yes 'Use the guided profile form?' $true) { Read-Candidate }
                else { Start-Process -FilePath 'notepad.exe' -ArgumentList ('"' + $script:CandidateFile + '"') -Wait }
                $null = Prepare-Runtime; Ingest-Candidate
                if (Read-Yes 'Restart background agent?' $true) { Enable-Startup }
            }
            '5' { Stop-Agent; $null = Prepare-Runtime; Configure-Integrations; if (Read-Yes 'Restart background agent?' $true) { Enable-Startup } }
            '6' { $null = Prepare-Runtime; Invoke-Native $script:Binary @('--config', $script:ConfigFile, 'status'); Invoke-Native $script:Binary @('--config', $script:ConfigFile, 'doctor', '--probe-models'); Invoke-Native (Find-Executable @('ollama.exe')) @('ps') }
            '7' { $null = Prepare-Runtime; Invoke-Native $script:Binary @('--config', $script:ConfigFile, 'chat') }
            'A' {
                $null = Prepare-Runtime
                $question = Read-Answer 'Question or matching phrase' '' -Required
                $answer = Read-Answer 'Your factual answer' '' -Required
                $arguments = @('--config', $script:ConfigFile, 'answers', 'add', $question, $answer)
                if (Read-Yes 'Sensitive answer (e.g. work authorization, sponsorship, demographics)?' $true) { $arguments += '--sensitive' }
                Invoke-Native $script:Binary $arguments
            }
            '8' { Start-Process explorer.exe $script:Root; Start-Process notepad.exe ('"' + $script:ConfigFile + '"') -Wait; Write-Host 'Restart the background task (option 1) after config changes.' }
            '9' { Stop-Agent; Unregister-ScheduledTask -TaskName (Task-Name) -Confirm:$false -ErrorAction SilentlyContinue; Write-Host 'Agent stopped; sign-in startup disabled.' }
            'L' {
                Stop-Agent; $live = Read-Yes 'Enable LIVE delivery? Each email/submission still needs human approval.'
                Update-ConfigValue '' 'dry_run' (-not $live); Update-ConfigValue 'safety' 'dry_run' (-not $live)
                if (Read-Yes 'Restart background agent?' $true) { Enable-Startup }
            }
            'S' { Run-Setup }
            default { Write-Host 'Choose one of the displayed options.' -ForegroundColor Yellow }
        }
    }
}

if ($LibraryOnly) { return }
if ($Mode -eq 'verify-bundle') {
    $null = Get-BundledSource $LauncherPath
    Write-Host 'PASS bundled application source checksum'
    return
}
try {
    if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT -or -not [Environment]::Is64BitOperatingSystem) { throw 'This launcher requires 64-bit Windows 10/11 on an x64 PC.' }
    if (-not $LauncherPath -or -not (Test-Path -LiteralPath $LauncherPath)) { throw 'Run the complete Get-Hired-Windows.cmd file.' }
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    [Console]::OutputEncoding = $script:Utf8
    $OutputEncoding = $script:Utf8
    [IO.Directory]::CreateDirectory($script:Root) | Out-Null
    # Restrict this per-user directory before writing credentials or career data.
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $acl = New-Object Security.AccessControl.DirectorySecurity
    $acl.SetAccessRuleProtection($true, $false)
    $rule = New-Object Security.AccessControl.FileSystemAccessRule($identity.User, 'FullControl', 'ContainerInherit,ObjectInherit', 'None', 'Allow')
    $acl.AddAccessRule($rule)
    Set-Acl -LiteralPath $script:Root -AclObject $acl
    $script:Settings = Load-Settings
    if ([IO.Path]::GetFullPath($LauncherPath) -ne [IO.Path]::GetFullPath($script:InstalledLauncher)) {
        Copy-Item -LiteralPath $LauncherPath -Destination $script:InstalledLauncher -Force
    }
    Set-Location $script:Root
    if ($Mode -eq 'background') {
        if (-not $script:Settings.SetupComplete) { throw 'Complete interactive setup before enabling the background agent.' }
        $null = Prepare-Runtime
        Ingest-Candidate
        Run-Background
    } elseif ($Mode -eq 'stop') { Stop-Agent }
    else {
        Write-Host 'First setup installs dependencies, downloads selected models, and builds the bundled app.' -ForegroundColor Cyan
        Write-Host 'Allow about 40 GB free space for models, compiler, browser and build cache. Keep an up-to-date NVIDIA driver.'
        if (-not $script:Settings.SetupComplete -or $Mode -eq 'setup') { Run-Setup }
        Show-Menu
    }
} catch {
    Write-Host ("`nERROR: " + $_.Exception.Message) -ForegroundColor Red
    if ($Mode -eq 'background') {
        [IO.Directory]::CreateDirectory((Join-Path $script:Root 'logs')) | Out-Null
        Add-Content -LiteralPath (Join-Path $script:Root 'logs\launcher-error.log') -Value ([DateTime]::UtcNow.ToString('o') + ' ' + $_.Exception.Message)
    } else { $null = Read-Host 'Press Enter to close. Fix the message above, then run the same file again' }
    exit 1
}
