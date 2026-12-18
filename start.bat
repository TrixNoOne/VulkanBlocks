@echo off
echo ==========================================
echo  VULKAN BLOCKS
echo ==========================================
echo.
echo Starting Vulkan Blocks...

if exist "README.md" (
    echo [OK] README.md found
) else (
    echo [ERROR] README.md not found!
    pause
    exit /b 1
)

echo.
echo Checking Rust workspace...
if exist "Cargo.toml" (
    echo [OK] Cargo.toml found
) else (
    echo [ERROR] Cargo.toml not found
    pause
    exit /b 1
)

echo.
echo Starting Rust dashboard...
where cargo >nul 2>nul
if errorlevel 1 (
    echo [ERROR] Cargo not found. Install Rust with rustup first.
    pause
    exit /b 1
)
cargo run -p vulkan-node
if errorlevel 1 (
    echo [ERROR] Vulkan Rust dashboard failed to start.
    pause
    exit /b 1
)