# Gets the game data Voxspire needs. It downloads Mojang's own server from Mojang, reads the data out of it on
# this computer and keeps only that. start.bat runs this once, before the first start.
param([string]$Folder = "$PSScriptRoot\data", [switch]$AcceptEula, [string]$Java, [switch]$KeepWork)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # Downloads are many times slower with the progress bar.
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$version = '26.4.1'
$done = "$Folder\ready.txt"
# An update of Voxspire can need the data of a newer Minecraft.
if ((Test-Path $done) -and (Get-Content $done -Raw).Contains("Minecraft $version,")) { exit 0 }

Write-Host ''
Write-Host "Voxspire needs some data of Minecraft $version that we may not give you ourselves."
Write-Host 'This setup downloads the official server from Mojang (about 60 MB) and, if it is missing, Java (about 60 MB).'
Write-Host 'It reads the data on this computer and removes both afterwards. This takes a few minutes, only once.'
Write-Host ''
if (-not $AcceptEula) {
    Write-Host 'To go on, you have to agree to the Minecraft EULA: https://aka.ms/MinecraftEULA'
    if ((Read-Host 'Type yes if you agree') -ne 'yes') { Write-Host 'Nothing was downloaded.'; exit 1 }
}

$work = "$Folder\work"
function Get-Checked([string]$Url, [string]$To, [string]$Hash, [string]$Kind) {
    Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $To -UserAgent 'Voxspire-setup'
    if ((Get-FileHash $To -Algorithm $Kind).Hash -ne $Hash) { throw "The download from $Url is damaged. Please try again." }
}
function Start-Java([string]$Name, [string[]]$Arguments) {
    $quoted = $Arguments | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }
    $p = Start-Process $script:Java -ArgumentList $quoted -WorkingDirectory $work -NoNewWindow -PassThru -RedirectStandardOutput "$work\$Name.log" -RedirectStandardError "$work\$Name.err"
    $null = $p.Handle   # Without this, Windows PowerShell forgets the exit code.
    $p | Add-Member -NotePropertyName Task -NotePropertyValue $Name -PassThru
}
function Wait-Java($All) {
    foreach ($p in $All) {
        $p.WaitForExit()
        if ($p.ExitCode -ne 0) { throw "Reading the data failed at '$($p.Task)'. The reason is in $work\$($p.Task).err and .log" }
    }
}

try {
    if (Test-Path $work) { Remove-Item -Recurse -Force $work }
    New-Item -ItemType Directory -Force $work | Out-Null

    if (-not $Java) {
        $found = Get-Command java.exe -ErrorAction SilentlyContinue
        # The version is written to the error output, which Windows PowerShell would take for a mistake.
        if ($found) {
            $text = cmd /c "`"$($found.Source)`" -version 2>&1" | Out-String
            if ($text -match '"(\d+)' -and [int]$Matches[1] -ge 25) { $Java = $found.Source }
        }
    }
    if (-not $Java) {
        Write-Host '1/4 Downloading Java ...'
        $info = (Invoke-RestMethod 'https://api.adoptium.net/v3/assets/latest/25/hotspot?architecture=x64&image_type=jre&os=windows&vendor=eclipse' -UserAgent 'Voxspire-setup')[0].binary.package
        Get-Checked $info.link "$work\java.zip" $info.checksum 'SHA256'
        Expand-Archive "$work\java.zip" "$work\java"
        $Java = (Get-ChildItem "$work\java" -Recurse -Filter java.exe | Select-Object -First 1).FullName
    } else { Write-Host "1/4 Using the Java that is already here: $Java" }

    Write-Host "2/4 Downloading Minecraft's server from Mojang ..."
    $all = Invoke-RestMethod 'https://piston-meta.mojang.com/mc/game/version_manifest_v2.json' -UserAgent 'Voxspire-setup'
    $one = Invoke-RestMethod ($all.versions | Where-Object id -eq $version).url -UserAgent 'Voxspire-setup'
    Get-Checked $one.downloads.server.url "$work\server.jar" $one.downloads.server.sha1 'SHA1'

    Write-Host '3/4 Reading its data ...'
    Wait-Java @(Start-Java 'reports' @('-DbundlerMainClass=net.minecraft.data.Main', '-jar', 'server.jar', '--reports', '--server', '--output', 'generated'))
    $inner = "$work\versions\$version\server-$version.jar"
    $jars = @("$PSScriptRoot\tools\setup.jar", $inner) + (Get-ChildItem "$work\libraries" -Recurse -Filter *.jar).FullName
    # The list is too long for a command line, so it goes into a file. Java wants forward slashes there.
    $list = '-cp "' + (($jars -join ';') -replace '\\', '/') + '"'
    [IO.File]::WriteAllText("$work\classpath.txt", $list)
    New-Item -ItemType Directory -Force "$work\gamedata", "$work\mobs" | Out-Null
    $common = @('--enable-native-access=ALL-UNNAMED', '--sun-misc-unsafe-memory-access=allow', '-Dfile.encoding=UTF-8', "@$work\classpath.txt")
    Wait-Java @(
        (Start-Java 'game' ($common + 'GameData', "$work\gamedata")), (Start-Java 'colours' ($common + 'MapColors', "$work\gamedata")),
        (Start-Java 'recipes' ($common + 'RecipeBook', "$work\gamedata")), (Start-Java 'advancements' ($common + 'Advancements', "$work\gamedata")),
        (Start-Java 'mobs' ($common + 'MobOracle', "$work\mobs\mobs.json"))
    )
    Move-Item "$work\mobs\mobs.json" "$work\gamedata\mobs.json"

    Write-Host '4/4 Putting it in place ...'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($inner)
    try {
        foreach ($e in $zip.Entries) {
            if ($e.FullName -eq 'assets/minecraft/lang/en_us.json' -or $e.FullName -like 'data/minecraft/structure/*.nbt') {
                $to = "$work\source\$($e.FullName -replace '/', '\')"
                New-Item -ItemType Directory -Force (Split-Path $to) | Out-Null
                [IO.Compression.ZipFileExtensions]::ExtractToFile($e, $to)
            }
        }
    } finally { $zip.Dispose() }
    foreach ($part in 'gamedata', 'source', 'datagen') { if (Test-Path "$Folder\$part") { Remove-Item -Recurse -Force "$Folder\$part" } }
    New-Item -ItemType Directory -Force "$Folder\datagen\generated" | Out-Null
    Move-Item "$work\generated\data", "$work\generated\reports" "$Folder\datagen\generated"
    Move-Item "$work\gamedata", "$work\source" $Folder
    if (-not $KeepWork) { Remove-Item -Recurse -Force $work }
    [IO.File]::WriteAllText($done, "Game data of Minecraft $version, made on this computer from Mojang's server. Delete this folder to make it again.`r`n")
    Write-Host 'The setup is done. The first start can take a minute; after that it takes seconds.'
    exit 0
} catch {
    Write-Host ''
    Write-Host "The setup did not work: $($_.Exception.Message)"
    Write-Host 'Run start.bat to try again.'
    exit 1
}
