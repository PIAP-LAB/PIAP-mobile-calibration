param(
    [string]$KeystorePath = "piap-release.jks",
    [string]$Alias = "piap-release",
    [string]$StorePassword,
    [string]$KeyPassword
)

$ErrorActionPreference = "Stop"

$keytool = Get-Command keytool -ErrorAction SilentlyContinue
if (-not $keytool) {
    if ($env:JAVA_HOME -and (Test-Path "$env:JAVA_HOME\bin\keytool.exe")) {
        $keytool = "$env:JAVA_HOME\bin\keytool.exe"
    } else {
        throw "Could not find 'keytool'. Install JDK 17+ or set JAVA_HOME."
    }
} else {
    $keytool = $keytool.Source
}

if (-not $StorePassword) {
    $sec = Read-Host "Enter keystore password (min 6 chars)" -AsSecureString
    $StorePassword = [Runtime.InteropServices.Marshal]::PtrToStringAuto(
        [Runtime.InteropServices.Marshal]::SecureStringToBSTR($sec)
    )
}
if (-not $KeyPassword) {
    $KeyPassword = $StorePassword
}

if (Test-Path $KeystorePath) {
    throw "Keystore '$KeystorePath' already exists. Move or specify a different -KeystorePath."
}

& $keytool -genkeypair -v `
    -keystore $KeystorePath `
    -alias $Alias `
    -keyalg RSA `
    -keysize 2048 `
    -validity 10000 `
    -storepass $StorePassword `
    -keypass $KeyPassword `
    -dname "CN=PIAP Calibration Suite, OU=PIAP-LAB, O=Lukasiewicz - PIAP, C=PL"

if ($LASTEXITCODE -ne 0) {
    throw "keytool failed with exit code $LASTEXITCODE"
}

$bytes = [System.IO.File]::ReadAllBytes((Resolve-Path $KeystorePath))
$b64 = [Convert]::ToBase64String($bytes)
$b64Path = "$KeystorePath.base64.txt"
[System.IO.File]::WriteAllText($b64Path, $b64)

Write-Host ""
Write-Host "Keystore generated: $KeystorePath" -ForegroundColor Green
Write-Host "Base64 written to:  $b64Path (gitignored)" -ForegroundColor Green
Write-Host ""
Write-Host "Add these 4 repository secrets in GitHub:" -ForegroundColor Cyan
Write-Host "https://github.com/PIAP-LAB/PIAP-mobile-callibration/settings/secrets/actions"
Write-Host "  1. ANDROID_KEYSTORE_BASE64   = <contents of $b64Path>"
Write-Host "  2. ANDROID_KEYSTORE_PASSWORD = <your keystore password>"
Write-Host "  3. ANDROID_KEY_ALIAS         = $Alias"
Write-Host "  4. ANDROID_KEY_PASSWORD      = <your key password>"
