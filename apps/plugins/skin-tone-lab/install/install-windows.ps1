# Copies Skin Tone Lab into a permanent plug-ins folder, then tells you the one setting to change.
$dest = Join-Path $env:USERPROFILE "LuigiPlugins"
New-Item -ItemType Directory -Force -Path $dest | Out-Null
Copy-Item (Join-Path $PSScriptRoot "..\plugin\org.luigi.skin-tone-lab.wasm") $dest -Force
Write-Host "Installed to $dest"
Write-Host "Now in the app: Edit > Preferences > Plug-ins > tick 'Use Additional Plug-ins Folder' and set it to:"
Write-Host "  $dest"
Write-Host "Restart the app. Skin Tone Lab appears under Filter > Plug-ins."
