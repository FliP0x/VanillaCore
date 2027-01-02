# Produces reference answers from Mojang's 26.4.1 server classes. Needs Java 25 and the unpacked server.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\..\.."
$ref = "$root\reference\26.4.1"
$java = (Get-ChildItem "$root\reference\tools\jdk25" -Directory | Select-Object -First 1).FullName + '\bin\java.exe'
$jars = @("$ref\unpacked\META-INF\versions\26.4.1\server-26.4.1.jar") +
    (Get-ChildItem "$ref\unpacked\META-INF\libraries" -Recurse -Filter *.jar).FullName
Push-Location $ref
try {
    foreach ($run in @(@("MathOracle", "oracle"), @("GameData", "gamedata"), @("MapColors", "gamedata"), @("RecipeBook", "gamedata"), @("Advancements", "gamedata"))) {
        & $java "-Dfile.encoding=UTF-8" -cp ($jars -join ";") "$PSScriptRoot\$($run[0]).java" "$ref\$($run[1])"
        if ($LASTEXITCODE -ne 0) { throw "$($run[0]) failed with exit code $LASTEXITCODE" }
    }
} finally { Pop-Location }
Get-ChildItem "$ref\oracle", "$ref\gamedata" | Select-Object Name, Length
