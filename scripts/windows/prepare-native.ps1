# Build the pinned CPU-only OpenCV runtime. Run explicitly from an x64 VS developer shell.
[CmdletBinding()]
param([int]$Jobs = 8)
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'This script requires Windows.' }
if ($Jobs -lt 1) { throw 'Jobs must be positive.' }
foreach ($tool in @('cmake.exe', 'cl.exe', 'tar.exe')) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "Missing $tool. Use the Visual Studio x64 Native Tools shell with CMake installed." }
}
$projectRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$cacheRoot = Join-Path $projectRoot '.native-build'
$version = '4.12.0'
$expectedHash = '44c106d5bb47efec04e531fd93008b3fcd1d27138985c5baf4eafac0e1ec9e9d'
$archive = Join-Path $cacheRoot "opencv-$version.tar.gz"
$source = Join-Path $cacheRoot "opencv-$version"
$build = Join-Path $cacheRoot "opencv-$version-windows-x64-build"
$prefix = Join-Path $cacheRoot "opencv-$version-windows-x64-install"
$resources = Join-Path $projectRoot 'src-tauri/resources/native-windows'
New-Item -ItemType Directory -Force -Path $cacheRoot, $resources | Out-Null
if (-not (Test-Path -LiteralPath $archive) -or (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $expectedHash) {
    $download = "$archive.download"
    Invoke-WebRequest -Uri "https://github.com/opencv/opencv/archive/refs/tags/$version.tar.gz" -OutFile $download
    if ((Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash.ToLowerInvariant() -ne $expectedHash) { throw 'OpenCV archive checksum mismatch.' }
    Move-Item -LiteralPath $download -Destination $archive -Force
}
if (-not (Test-Path -LiteralPath (Join-Path $source 'CMakeLists.txt'))) {
    & tar.exe -xf $archive -C $cacheRoot
    if ($LASTEXITCODE -ne 0) { throw 'Could not extract the verified OpenCV source.' }
}
$options = @(
    '-DBUILD_LIST=core,imgproc,dnn,objdetect', '-DBUILD_SHARED_LIBS=ON', '-DBUILD_WITH_STATIC_CRT=OFF', '-DBUILD_opencv_world=OFF',
    '-DBUILD_TESTS=OFF', '-DBUILD_PERF_TESTS=OFF', '-DBUILD_EXAMPLES=OFF', '-DBUILD_DOCS=OFF',
    '-DBUILD_JAVA=OFF', '-DBUILD_opencv_apps=OFF', '-DBUILD_opencv_python2=OFF', '-DBUILD_opencv_python3=OFF',
    '-DBUILD_PROTOBUF=ON', '-DWITH_PROTOBUF=ON', '-DPROTOBUF_UPDATE_FILES=OFF', '-DBUILD_ZLIB=ON',
    '-DWITH_IPP=OFF', '-DWITH_ITT=OFF', '-DWITH_OPENCL=OFF', '-DWITH_OPENVINO=OFF', '-DWITH_CUDA=OFF',
    '-DWITH_LAPACK=OFF', '-DWITH_EIGEN=OFF', '-DWITH_TBB=OFF', '-DWITH_OPENMP=OFF', '-DWITH_VULKAN=OFF',
    '-DWITH_FFMPEG=OFF', '-DWITH_GSTREAMER=OFF', '-DWITH_MSMF=OFF', '-DWITH_DSHOW=OFF',
    '-DWITH_JPEG=OFF', '-DWITH_PNG=OFF', '-DWITH_TIFF=OFF', '-DWITH_WEBP=OFF', '-DWITH_OPENEXR=OFF',
    '-DWITH_OPENJPEG=OFF', '-DWITH_AVIF=OFF', '-DWITH_QUIRC=OFF', '-DWITH_OBSENSOR=OFF', '-DWITH_ADE=OFF',
    '-DOPENCV_ENABLE_NONFREE=OFF', '-DOPENCV_DNN_OPENCL=OFF', '-DOPENCV_DNN_CUDA=OFF',
    '-DCMAKE_FIND_USE_PACKAGE_REGISTRY=OFF', '-DCMAKE_FIND_USE_SYSTEM_PACKAGE_REGISTRY=OFF'
)
& cmake.exe -S $source -B $build -G 'Visual Studio 17 2022' -A x64 "-DCMAKE_INSTALL_PREFIX=$prefix" @options
if ($LASTEXITCODE -ne 0) { throw 'OpenCV configuration failed.' }
& cmake.exe --build $build --config Release --parallel $Jobs
if ($LASTEXITCODE -ne 0) { throw 'OpenCV build failed.' }
& cmake.exe --install $build --config Release
if ($LASTEXITCODE -ne 0) { throw 'OpenCV installation failed.' }
$runtimeDirectory = Join-Path $prefix 'x64/vc17/bin'
if (-not (Test-Path -LiteralPath $runtimeDirectory)) { $runtimeDirectory = Join-Path $prefix 'bin' }
$libraries = @(Get-ChildItem -LiteralPath $runtimeDirectory -Filter '*.dll' -File)
if ($libraries.Count -eq 0) { throw 'No OpenCV runtime DLLs were built.' }
$libraries | ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $resources -Force }
if (-not $env:VCToolsRedistDir) { throw 'VCToolsRedistDir is missing. Use the Visual Studio x64 Native Tools shell.' }
$crtDirectory = Join-Path $env:VCToolsRedistDir 'x64/Microsoft.VC143.CRT'
$crt = @(Get-ChildItem -LiteralPath $crtDirectory -Filter '*.dll' -File)
if ($crt.Count -eq 0) { throw 'The redistributable MSVC runtime is missing.' }
$crt | ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $resources -Force }
$licenses = Join-Path $resources 'native-licenses'
New-Item -ItemType Directory -Force -Path $licenses | Out-Null
foreach ($relative in @('LICENSE', '3rdparty/protobuf/LICENSE', '3rdparty/zlib/README', '3rdparty/zlib/zlib.h')) {
    $license = Join-Path $source $relative
    if (Test-Path -LiteralPath $license) { Copy-Item -LiteralPath $license -Destination (Join-Path $licenses ($relative.Replace('/', '-'))) -Force }
}
[System.IO.File]::WriteAllText((Join-Path $cacheRoot 'opencv-windows-x64.prefix'), $prefix, [System.Text.UTF8Encoding]::new($false))
Write-Output "Prepared OpenCV $version for Windows x64 at $prefix"
