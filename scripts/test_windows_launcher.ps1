param([string]$Launcher = (Join-Path $PSScriptRoot '..\dist\Get-Hired-Windows.cmd'), [string]$AgentBinary = '')
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2.0
$script:Assertions = 0
function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw "FAIL: $Message" }
    $script:Assertions++
}
$raw = [IO.File]::ReadAllText([IO.Path]::GetFullPath($Launcher))
$code = ($raw -split '(?m)^#==GET_HIRED_POWERSHELL==\r?$', 2)[1]
$code = ($code -split '(?m)^#==GET_HIRED_SOURCE_ZIP==\r?$', 2)[0]
$tokens = $null; $parseErrors = $null
$null = [Management.Automation.Language.Parser]::ParseInput($code, [ref]$tokens, [ref]$parseErrors)
Assert-True ($parseErrors.Count -eq 0) ("PowerShell parser: " + ($parseErrors | Out-String))
$testDirectory = Join-Path ([IO.Path]::GetTempPath()) ('get hired ' + [char]0x3bb + ' ' + [guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($testDirectory) | Out-Null
try {
    . ([scriptblock]::Create($code)) -LibraryOnly -InstallRoot $testDirectory -LauncherPath ([IO.Path]::GetFullPath($Launcher))
    $script:Settings = New-Settings
    Assert-True ($script:Settings.ScoringModel -eq 'qwen2.5:14b-instruct') 'RTX 4080 default model'
    Assert-True ((Normalize-Model 'qwen2.5') -eq 'qwen2.5:latest') 'implicit latest tag'
    Assert-True ((Normalize-Model 'library/qwen2.5:14b-instruct') -eq 'library/qwen2.5:14b-instruct') 'explicit namespace/tag'
    foreach ($invalid in @('bad model', 'qwen3:cloud', 'qwen3:8b-cloud', 'model;exit', "model`ninjected")) {
        $rejected = $false
        try { $null = Normalize-Model $invalid } catch { $rejected = $true }
        Assert-True $rejected ('reject invalid/cloud model ' + $invalid)
    }
    Assert-True ((Role-Alias 'scoring') -eq (Role-Alias 'drafting')) 'same chat model shares one alias'
    $script:Settings.DraftingModel = 'qwen2.5:7b-instruct'
    Assert-True ((Role-Alias 'scoring') -ne (Role-Alias 'drafting')) 'different role models have distinct aliases'
    $script:Settings = New-Settings

    $fixture = "dry_run = true`r`n[scoring_llm]`r`nmodel = `"old`"`r`n[drafting_llm]`r`nmodel = `"old`"`r`n[telegram]`r`nenabled = false`r`n"
    $updated = Set-TomlValue $fixture 'drafting_llm' 'model' 'qwen2.5:14b-instruct'
    $updated = Set-TomlValue $updated '' 'database_path' (Join-Path $testDirectory 'data\agent.db')
    $updated = Set-TomlValue $updated 'sources' 'keywords' @('Rust', 'backend')
    $updated = Set-TomlValue $updated 'sources' 'rss_feeds' @()
    $updated = Set-TomlValue $updated 'scoring_llm' 'temperature' 0.2
    Assert-True ($updated.Contains('model = "old"')) 'model change preserves other role section'
    Assert-True ($updated.Contains('enabled = false')) 'model change preserves integration configuration'
    Assert-True ($updated.Contains('rss_feeds = []')) 'empty arrays remain TOML arrays'
    Write-AtomicText $script:ConfigFile $updated
    Write-AtomicText $script:ConfigFile $updated
    $bytes = [IO.File]::ReadAllBytes($script:ConfigFile)
    Assert-True (-not ($bytes[0] -eq 239 -and $bytes[1] -eq 187 -and $bytes[2] -eq 191)) 'UTF-8 configuration has no BOM'
    if ($AgentBinary) {
        & $AgentBinary --config $script:ConfigFile config show | Out-Null
        Assert-True ($LASTEXITCODE -eq 0) 'Rust application parses generated TOML with Unicode/space paths'
    }
    $commented = Set-TomlValue "[drafting_llm] # user comment`r`nmodel = `"old`"`r`n" 'drafting_llm' 'model' 'new:latest'
    Assert-True (([regex]::Matches($commented, '\[drafting_llm\]').Count) -eq 1 -and $commented.Contains('new:latest')) 'commented section headers update without duplicate sections'
    $special = ConvertTo-TomlValue ('path $& "quote" ' + [char]0x3bb)
    Assert-True (($special | ConvertFrom-Json) -eq ('path $& "quote" ' + [char]0x3bb)) 'TOML/JSON string escaping preserves literal symbols and Unicode'
    $childShell = Join-Path $PSHOME 'pwsh'
    if (-not (Test-Path -LiteralPath $childShell)) { $childShell = Join-Path $PSHOME 'powershell.exe' }
    $output = @(Invoke-Native $childShell @('-NoProfile', '-Command', 'Write-Output native-ok; exit 0'))
    Assert-True ($output.Count -eq 0) 'native setup output does not contaminate returned paths'
    $failed = $false
    try { Invoke-Native $childShell @('-NoProfile', '-Command', 'exit 7') } catch { $failed = $true }
    Assert-True $failed 'native nonzero exits stop setup'
    Save-Settings
    $script:Settings = Load-Settings
    Assert-True ($script:Settings.ContextTokens -eq 16384) 'settings survive save/load'
    Write-AtomicText $script:SettingsFile '{"ScoringModel":"custom:latest"}'
    $loaded = Load-Settings
    Assert-True ($loaded.ScoringModel -eq 'custom:latest' -and $loaded.EmbeddingModel -eq 'qwen3-embedding:0.6b') 'older/partial settings retain new defaults'

    $command = New-BackgroundCommand "C:\Users\O'Brien\Career Agent\Get-Hired-Windows.cmd"
    $tokens = $null; $parseErrors = $null
    $null = [Management.Automation.Language.Parser]::ParseInput($command, [ref]$tokens, [ref]$parseErrors)
    Assert-True ($parseErrors.Count -eq 0) 'background command safely quotes apostrophes and spaces'
    Assert-True ($command.Contains('-Mode background')) 'scheduled task uses noninteractive background mode'
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($command))
    Assert-True ([Text.Encoding]::Unicode.GetString([Convert]::FromBase64String($encoded)) -eq $command) 'scheduled command encoding roundtrip'

    $bundle = Get-BundledSource $LauncherPath
    Assert-True ($bundle.Length -gt 10000) 'embedded application source present and checksum valid'
    $extracted = Expand-BundledSource
    Assert-True (Test-Path -LiteralPath (Join-Path $extracted 'Cargo.lock')) 'embedded source extraction'
    Assert-True (Test-Path -LiteralPath (Join-Path $extracted 'sidecar/playwright/index.mjs')) 'browser sidecar included'
    Assert-True ((Expand-BundledSource) -eq $extracted) 'completed extraction is reusable'

    # Pure mock Ollama server: no packages, GPU, downloads or network calls.
    $script:AvailableModels = @('qwen2.5:14b-instruct')
    $script:NativeCalls = New-Object 'System.Collections.Generic.List[object]'
    function Ensure-Ollama { return 'ollama-test.exe' }
    function Invoke-RestMethod { param($Uri, $TimeoutSec)
        return [pscustomobject]@{ models = @($script:AvailableModels | ForEach-Object { [pscustomobject]@{ name = $_ } }) }
    }
    function Invoke-Native { param([string]$Command, [string[]]$Arguments)
        $script:NativeCalls.Add([pscustomobject]@{ Command = $Command; Arguments = $Arguments })
        if ($Arguments[0] -in @('pull', 'create')) { $script:AvailableModels += $Arguments[1] }
    }
    $script:Settings = New-Settings
    Prepare-Models
    $pulls = @($script:NativeCalls | Where-Object { $_.Arguments[0] -eq 'pull' })
    $creates = @($script:NativeCalls | Where-Object { $_.Arguments[0] -eq 'create' })
    Assert-True ($pulls.Count -eq 1 -and $pulls[0].Arguments[1] -eq 'qwen3-embedding:0.6b') 'pull only missing models'
    Assert-True ($creates.Count -eq 1 -and $creates[0].Arguments[1] -eq 'get-hired-chat:latest') 'one chat alias for shared scoring/drafting model'
    $before = $script:NativeCalls.Count
    Prepare-Models
    Assert-True ($script:NativeCalls.Count -eq $before) 'repeat startup skips cached models and unchanged aliases'
    $script:Settings.DraftingModel = 'qwen2.5:7b-instruct'
    Prepare-Models
    $pulls = @($script:NativeCalls | Where-Object { $_.Arguments[0] -eq 'pull' })
    Assert-True ($pulls.Count -eq 2 -and $pulls[1].Arguments[1] -eq 'qwen2.5:7b-instruct') 'model change pulls the newly selected model'
    $script:ConfigFile = Join-Path $testDirectory 'apply-models.toml'
    Write-AtomicText $script:ConfigFile $fixture
    Apply-Models
    Set-LocalModelEnvironment
    Assert-True ($env:GET_HIRED__SCORING_LLM__BASE_URL -eq 'http://127.0.0.1:11434/v1') 'local endpoint enforced'
    Assert-True ($env:GET_HIRED__DRAFTING_LLM__MODEL -eq 'get-hired-drafting:latest') 'new model reaches runtime configuration'
    $config = [IO.File]::ReadAllText($script:ConfigFile)
    Assert-True ($config.Contains('model = "get-hired-drafting:latest"')) 'model changes persist in TOML'
    Assert-True ($config.Contains('enabled = false')) 'model changes preserve Telegram configuration'
    # Native configuration is authoritative; upgrading an old launcher migrates credentials once.
    $env:GET_HIRED__DRAFTING_LLM__MODEL = 'stale-launcher-model'
    $env:GET_HIRED__TELEGRAM__BOT_TOKEN = 'stale-environment-token'
    Clear-ManagedEnvironment
    Assert-True (-not $env:GET_HIRED__DRAFTING_LLM__MODEL -and -not $env:GET_HIRED__TELEGRAM__BOT_TOKEN) 'native settings are not masked by legacy process overrides'
    $script:MigrationSecrets = @{ GET_HIRED__TELEGRAM__BOT_TOKEN = 'legacy-token'; GET_HIRED__GMAIL__REFRESH_TOKEN = 'legacy-refresh'; GITHUB_TOKEN = 'github-fixture' }
    $originalReadSecrets = (Get-Item Function:Read-Secrets).ScriptBlock
    $originalSaveSecrets = (Get-Item Function:Save-Secrets).ScriptBlock
    function Read-Secrets { return $script:MigrationSecrets.Clone() }
    function Save-Secrets($Values) { $script:MigrationSecrets = $Values.Clone() }
    Write-AtomicText $script:SecretFile 'legacy encrypted fixture'
    Migrate-LegacySecrets
    $migrated = [IO.File]::ReadAllText($script:ConfigFile)
    Assert-True ($migrated.Contains('legacy-token') -and $migrated.Contains('legacy-refresh')) 'legacy integration secrets migrate into protected native config'
    Assert-True ($script:Settings.NativeSetup -and $script:MigrationSecrets.Count -eq 1) 'migration checkpoint removes stale integration secret copies'
    Update-ConfigValue 'telegram' 'bot_token' 'new-native-token'
    Migrate-LegacySecrets
    Load-SecretEnvironment
    Assert-True (([IO.File]::ReadAllText($script:ConfigFile)).Contains('new-native-token')) 'repeat startup does not resurrect unlinked or replaced Telegram credentials'
    Assert-True (-not $env:GET_HIRED__TELEGRAM__BOT_TOKEN -and $env:GITHUB_TOKEN -eq 'github-fixture') 'only GitHub legacy token is loaded into environment'
    Update-ConfigValue 'drafting_llm' 'provider' 'faux'
    Update-ConfigValue 'drafting_llm' 'model' 'native-user-choice'
    Initialize-Config $extracted
    Assert-True (([IO.File]::ReadAllText($script:ConfigFile)).Contains('model = "native-user-choice"')) 'initialization preserves native model selection'
    $script:Binary = 'Get-FakeNativeAgent'
    function Get-FakeNativeAgent { $global:LASTEXITCODE = 0; return 'false' }
    function Ensure-AgentBinary { return $extracted }
    function Ensure-Browser { param($Source) }
    function Refresh-Path { }
    $before = $script:NativeCalls.Count
    $null = Prepare-Runtime
    Assert-True ($script:NativeCalls.Count -eq $before) 'startup never reingests stale profiles or pulls launcher models'
    Assert-True (-not $env:GET_HIRED__DRAFTING_LLM__MODEL) 'startup honors configuration without pinning legacy model aliases'
    Set-Item Function:Read-Secrets $originalReadSecrets
    Set-Item Function:Save-Secrets $originalSaveSecrets
    [IO.File]::Delete($script:SecretFile)
    if ([Environment]::OSVersion.Platform -eq [PlatformID]::Win32NT) {
        $secret = @{ GITHUB_TOKEN = 'synthetic-unit-test-token' }
        Save-Secrets $secret
        $stored = [IO.File]::ReadAllText($script:SecretFile)
        Assert-True (-not $stored.Contains('synthetic-unit-test-token')) 'Windows DPAPI storage does not contain plaintext tokens'
        Assert-True ((Read-Secrets)['GITHUB_TOKEN'] -eq $secret.GITHUB_TOKEN) 'Windows DPAPI roundtrip'
    }
    Write-Host "PASS $script:Assertions launcher checks (no real downloads, installers or external actions)"
} finally {
    if ([IO.Directory]::Exists($testDirectory)) { [IO.Directory]::Delete($testDirectory, $true) }
}
# The intentional native-exit failure test must not leak exit 7 into CI's wrapper.
exit 0
