# Checks the finished Windows files of a signed release (release.yml, #436): TMOP.exe on its own and
# in every zip is signed, trusted, timestamped and the same file, and each .sha256 fits its file.
#
#   packaging\windows\check-signatures.ps1 -Dist dist [-AnySigner]
#
# -AnySigner is for a dry run with a test certificate: the signature must be there and fit the file,
# but Windows need not trust it. The Mesa DLLs in the server package are not TMOP's and stay unsigned.
param(
    [Parameter(Mandatory)] [string] $Dist,
    [string] $Publisher = 'SignPath Foundation',
    [switch] $AnySigner
)
$ErrorActionPreference = 'Stop'
$problems = @()
$tmp = Join-Path ([IO.Path]::GetTempPath()) ('tmop-signatures-' + [Guid]::NewGuid())
New-Item -ItemType Directory $tmp | Out-Null
try {
    $exes = @(Get-ChildItem $Dist -Filter *.exe -File | ForEach-Object { @{ Name = $_.Name; Path = $_.FullName } })
    $zips = @(Get-ChildItem $Dist -Filter *.zip -File)
    if (-not $exes -or -not $zips) { throw "No exe or no zip in $Dist" }
    foreach ($zip in $zips) {
        $dir = Join-Path $tmp $zip.BaseName
        Expand-Archive $zip.FullName -DestinationPath $dir
        $inZip = @(Get-ChildItem $dir -Filter *.exe -File -Recurse)
        if ($inZip.Name -notcontains 'TMOP.exe') { $problems += "$($zip.Name) holds no TMOP.exe" }
        $exes += @($inZip | ForEach-Object { @{ Name = "$($zip.Name) > $($_.Name)"; Path = $_.FullName } })
    }

    $hashes = @()
    foreach ($exe in $exes) {
        $hashes += (Get-FileHash $exe.Path -Algorithm SHA256).Hash
        $signature = Get-AuthenticodeSignature -LiteralPath $exe.Path
        $signer = $signature.SignerCertificate
        Write-Host "$($exe.Name): $($signature.Status), $(if ($signer) { $signer.Subject } else { 'no signer' })"
        if (-not $signer -or $signature.Status -in 'NotSigned', 'HashMismatch') {
            $problems += "$($exe.Name) has no signature that fits it ($($signature.Status))"
        } elseif (-not $AnySigner) {
            if ($signature.Status -ne 'Valid') { $problems += "$($exe.Name): $($signature.Status), $($signature.StatusMessage)" }
            $name = $signer.GetNameInfo('SimpleName', $false)
            if ($name -ne $Publisher) { $problems += "$($exe.Name) is signed by '$name', not '$Publisher'" }
            # Without a timestamp the signature ends with the certificate.
            if (-not $signature.TimeStamperCertificate) { $problems += "$($exe.Name) has no timestamp" }
        }
    }
    if (@($hashes | Select-Object -Unique).Count -ne 1) { $problems += 'The packages do not all hold the same TMOP.exe' }

    foreach ($file in Get-ChildItem $Dist -File | Where-Object { $_.Extension -in '.exe', '.zip' }) {
        $expected = "$((Get-FileHash $file.FullName -Algorithm SHA256).Hash.ToLower())  $($file.Name)"
        $sums = "$($file.FullName).sha256"
        if (-not (Test-Path $sums) -or (Get-Content $sums -Raw).Trim() -cne $expected) {
            $problems += "$($file.Name).sha256 is missing or is not that of the signed file"
        }
    }
} finally {
    Remove-Item $tmp -Recurse -Force
}
foreach ($problem in $problems) { Write-Host "::error::$problem" }
if ($problems) { exit 1 }
Write-Host "$($exes.Count) signed copies of TMOP.exe checked."
exit 0
