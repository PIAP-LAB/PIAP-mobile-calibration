#!/usr/bin/env python3
"""Inject the PIAP 'P' launcher icon (legacy + adaptive) and Android version metadata
into a Dioxus-generated Android Gradle project before assembling the release APK.
"""

from __future__ import annotations

import argparse
import re
from pathlib import Path
from xml.sax.saxutils import escape
from PIL import Image, ImageDraw

LEGACY_DENSITIES = {
    "mdpi": 48,
    "hdpi": 72,
    "xhdpi": 96,
    "xxhdpi": 144,
    "xxxhdpi": 192,
}

ADAPTIVE_DENSITIES = {
    "mdpi": 108,
    "hdpi": 162,
    "xhdpi": 216,
    "xxhdpi": 324,
    "xxxhdpi": 432,
}


def extract_p_glyph(icon_path: Path) -> Image.Image:
    """Crop the dark-blue PIAP 'P' glyph from inside the icon border and make white transparent."""
    img = Image.open(icon_path).convert("RGBA")
    w, h = img.size
    px = img.load()

    margin = min(24, w // 10, h // 10)
    xs: list[int] = []
    ys: list[int] = []
    for y in range(margin, h - margin):
        for x in range(margin, w - margin):
            r, g, _b, a = px[x, y]
            if a > 20 and r < 160 and g < 170:
                xs.append(x)
                ys.append(y)

    if not xs or not ys:
        return img

    pad = 3
    left = max(0, min(xs) - pad)
    top = max(0, min(ys) - pad)
    right = min(w, max(xs) + pad + 1)
    bottom = min(h, max(ys) + pad + 1)
    cropped = img.crop((left, top, right, bottom)).copy()

    # Make near-white background inside the crop transparent so it renders cleanly on any surface.
    cpx = cropped.load()
    cw, ch = cropped.size
    for y in range(ch):
        for x in range(cw):
            r, g, b, a = cpx[x, y]
            if a > 0 and r > 235 and g > 235 and b > 235:
                cpx[x, y] = (255, 255, 255, 0)

    return cropped


def render_centered(glyph: Image.Image, canvas_size: int, fill_ratio: float, bg_rgba: tuple[int, int, int, int]) -> Image.Image:
    """Scale the glyph proportionally to fit `fill_ratio * canvas_size` and center it."""
    canvas = Image.new("RGBA", (canvas_size, canvas_size), bg_rgba)
    target_box = max(1, int(round(canvas_size * fill_ratio)))
    gw, gh = glyph.size
    scale = min(target_box / gw, target_box / gh)
    nw = max(1, int(round(gw * scale)))
    nh = max(1, int(round(gh * scale)))
    resized = glyph.resize((nw, nh), Image.Resampling.LANCZOS)
    ox = (canvas_size - nw) // 2
    oy = (canvas_size - nh) // 2
    canvas.paste(resized, (ox, oy), resized)
    return canvas


def render_round_icon(glyph: Image.Image, canvas_size: int) -> Image.Image:
    """Render a circular white icon with the centered 'P' glyph."""
    square = render_centered(glyph, canvas_size, 0.68, (255, 255, 255, 255))
    mask = Image.new("L", (canvas_size, canvas_size), 0)
    draw = ImageDraw.Draw(mask)
    draw.ellipse((0, 0, canvas_size - 1, canvas_size - 1), fill=255)
    out = Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))
    out.paste(square, (0, 0), mask)
    return out


def find_app_dir(gradle_root: Path) -> Path:
    """Locate the Android `app` module folder containing `src/main/AndroidManifest.xml`."""
    direct = gradle_root / "app"
    if (direct / "src" / "main" / "AndroidManifest.xml").exists():
        return direct
    for manifest in gradle_root.rglob("AndroidManifest.xml"):
        if manifest.parent.name == "main" and manifest.parent.parent.name == "src":
            return manifest.parent.parent.parent
    raise FileNotFoundError(f"Could not find src/main/AndroidManifest.xml under {gradle_root}")


def inject_icons(res_dir: Path, glyph: Image.Image) -> None:
    """Clean old ic_launcher resources and write legacy + adaptive mipmap & XML assets."""
    for folder in res_dir.iterdir() if res_dir.exists() else []:
        if folder.is_dir() and (folder.name.startswith("mipmap") or folder.name.startswith("drawable")):
            for item in folder.glob("ic_launcher*"):
                item.unlink()

    for density, size in LEGACY_DENSITIES.items():
        mip_dir = res_dir / f"mipmap-{density}"
        mip_dir.mkdir(parents=True, exist_ok=True)
        render_centered(glyph, size, 0.72, (255, 255, 255, 255)).save(mip_dir / "ic_launcher.png")
        render_round_icon(glyph, size).save(mip_dir / "ic_launcher_round.png")

    for density, size in ADAPTIVE_DENSITIES.items():
        mip_dir = res_dir / f"mipmap-{density}"
        mip_dir.mkdir(parents=True, exist_ok=True)
        render_centered(glyph, size, 0.54, (0, 0, 0, 0)).save(mip_dir / "ic_launcher_foreground.png")

    values_dir = res_dir / "values"
    values_dir.mkdir(parents=True, exist_ok=True)
    (values_dir / "ic_launcher_background.xml").write_text(
        '<?xml version="1.0" encoding="utf-8"?>\n'
        "<resources>\n"
        '    <color name="ic_launcher_background">#FFFFFF</color>\n'
        "</resources>\n",
        encoding="utf-8",
    )

    anydpi_dir = res_dir / "mipmap-anydpi-v26"
    anydpi_dir.mkdir(parents=True, exist_ok=True)
    adaptive_xml = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
        '    <background android:drawable="@color/ic_launcher_background" />\n'
        '    <foreground android:drawable="@mipmap/ic_launcher_foreground" />\n'
        "</adaptive-icon>\n"
    )
    (anydpi_dir / "ic_launcher.xml").write_text(adaptive_xml, encoding="utf-8")
    (anydpi_dir / "ic_launcher_round.xml").write_text(adaptive_xml, encoding="utf-8")


def patch_manifest(manifest_path: Path) -> None:
    """Ensure `<application>` references `@mipmap/ic_launcher` and `@mipmap/ic_launcher_round`."""
    text = manifest_path.read_text(encoding="utf-8")
    if re.search(r'android:icon\s*=\s*"[^"]*"', text):
        text = re.sub(r'android:icon\s*=\s*"[^"]*"', 'android:icon="@mipmap/ic_launcher"', text)
    else:
        text = re.sub(r"<application\b", '<application android:icon="@mipmap/ic_launcher"', text, count=1)

    if re.search(r'android:roundIcon\s*=\s*"[^"]*"', text):
        text = re.sub(r'android:roundIcon\s*=\s*"[^"]*"', 'android:roundIcon="@mipmap/ic_launcher_round"', text)
    else:
        text = re.sub(r"<application\b", '<application android:roundIcon="@mipmap/ic_launcher_round"', text, count=1)

    manifest_path.write_text(text, encoding="utf-8")


def patch_app_name(res_dir: Path, manifest_path: Path, app_name: str) -> None:
    """Set `app_name` in `values/strings.xml` and point `android:label` in `AndroidManifest.xml` to it."""
    values_dir = res_dir / "values"
    values_dir.mkdir(parents=True, exist_ok=True)
    strings_path = values_dir / "strings.xml"
    escaped = escape(app_name)

    if strings_path.exists():
        strings_text = strings_path.read_text(encoding="utf-8")
        if re.search(r'<string\s+name="app_name"[^>]*>.*?</string>', strings_text, flags=re.DOTALL):
            strings_text = re.sub(
                r'<string\s+name="app_name"[^>]*>.*?</string>',
                f'<string name="app_name">{escaped}</string>',
                strings_text,
                flags=re.DOTALL,
            )
        else:
            strings_text = re.sub(
                r"</resources>",
                f'    <string name="app_name">{escaped}</string>\n</resources>',
                strings_text,
                count=1,
            )
    else:
        strings_text = (
            '<?xml version="1.0" encoding="utf-8"?>\n'
            "<resources>\n"
            f'    <string name="app_name">{escaped}</string>\n'
            "</resources>\n"
        )
    strings_path.write_text(strings_text, encoding="utf-8")

    manifest_text = manifest_path.read_text(encoding="utf-8")
    if re.search(r'android:label\s*=\s*"[^"]*"', manifest_text):
        manifest_text = re.sub(
            r'android:label\s*=\s*"[^"]*"',
            'android:label="@string/app_name"',
            manifest_text,
        )
    else:
        manifest_text = re.sub(
            r"<application\b",
            '<application android:label="@string/app_name"',
            manifest_text,
            count=1,
        )
    manifest_path.write_text(manifest_text, encoding="utf-8")


def patch_gradle_version(app_dir: Path, version_code: int, version_name: str) -> None:
    """Update `versionCode` and `versionName` in `build.gradle.kts` or `build.gradle`."""
    for name in ("build.gradle.kts", "build.gradle"):
        gradle_file = app_dir / name
        if not gradle_file.exists():
            continue
        text = gradle_file.read_text(encoding="utf-8")
        if name.endswith(".kts"):
            text = re.sub(r"\bversionCode\s*=\s*\d+", f"versionCode = {version_code}", text)
            text = re.sub(r'\bversionName\s*=\s*"[^"]*"', f'versionName = "{version_name}"', text)
        else:
            text = re.sub(r"\bversionCode\s+\d+", f"versionCode {version_code}", text)
            text = re.sub(r'\bversionName\s+"[^"]*"', f'versionName "{version_name}"', text)
        gradle_file.write_text(text, encoding="utf-8")


def inject_self_updater(app_dir: Path, res_dir: Path, manifest_path: Path) -> None:
    """Configure FileProvider, REQUEST_INSTALL_PACKAGES, and Java ApkUpdater helper."""
    xml_dir = res_dir / "xml"
    xml_dir.mkdir(parents=True, exist_ok=True)
    (xml_dir / "update_file_paths.xml").write_text(
        '<?xml version="1.0" encoding="utf-8"?>\n'
        "<paths>\n"
        '    <cache-path name="updates" path="updates/" />\n'
        '    <files-path name="files_updates" path="updates/" />\n'
        "</paths>\n",
        encoding="utf-8",
    )

    manifest_text = manifest_path.read_text(encoding="utf-8")
    if "android.permission.REQUEST_INSTALL_PACKAGES" not in manifest_text:
        manifest_text = re.sub(
            r"<application\b",
            '    <uses-permission android:name="android.permission.REQUEST_INSTALL_PACKAGES" />\n\n    <application',
            manifest_text,
            count=1,
        )

    if "androidx.core.content.FileProvider" not in manifest_text:
        provider_xml = (
            "        <provider\n"
            '            android:name="androidx.core.content.FileProvider"\n'
            '            android:authorities="${applicationId}.fileprovider"\n'
            '            android:exported="false"\n'
            '            android:grantUriPermissions="true">\n'
            "            <meta-data\n"
            '                android:name="android.support.FILE_PROVIDER_PATHS"\n'
            '                android:resource="@xml/update_file_paths" />\n'
            "        </provider>\n"
            "    </application>"
        )
        manifest_text = manifest_text.replace("</application>", provider_xml, 1)

    manifest_path.write_text(manifest_text, encoding="utf-8")

    java_dir = app_dir / "src" / "main" / "java" / "pl" / "piap" / "calibration"
    java_dir.mkdir(parents=True, exist_ok=True)
    (java_dir / "ApkUpdater.java").write_text(
        "package pl.piap.calibration;\n\n"
        "import android.content.Context;\n"
        "import android.content.Intent;\n"
        "import android.net.Uri;\n"
        "import android.os.Build;\n"
        "import android.provider.Settings;\n"
        "import androidx.core.content.FileProvider;\n"
        "import java.io.File;\n\n"
        "public final class ApkUpdater {\n"
        "    private ApkUpdater() {}\n\n"
        "    public static String getUpdatesDir(Context context) {\n"
        '        File dir = new File(context.getCacheDir(), "updates");\n'
        "        if (!dir.exists()) {\n"
        "            dir.mkdirs();\n"
        "        }\n"
        "        return dir.getAbsolutePath();\n"
        "    }\n\n"
        "    public static String installApk(Context context, String apkPath) {\n"
        "        try {\n"
        "            File apkFile = new File(apkPath);\n"
        "            if (!apkFile.exists()) {\n"
        '                return "ERR:Downloaded APK file not found: " + apkPath;\n'
        "            }\n"
        "            String packageName = context.getPackageName();\n"
        "            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O\n"
        "                    && !context.getPackageManager().canRequestPackageInstalls()) {\n"
        "                Intent permIntent = new Intent(\n"
        "                        Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,\n"
        '                        Uri.parse("package:" + packageName));\n'
        "                permIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);\n"
        "                context.startActivity(permIntent);\n"
        '                return "NEEDS_PERMISSION";\n'
        "            }\n"
        "            Uri apkUri = FileProvider.getUriForFile(\n"
        '                    context, packageName + ".fileprovider", apkFile);\n'
        "            Intent installIntent = new Intent(Intent.ACTION_VIEW);\n"
        '            installIntent.setDataAndType(apkUri, "application/vnd.android.package-archive");\n'
        "            installIntent.addFlags(\n"
        "                    Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION);\n"
        "            context.startActivity(installIntent);\n"
        '            return "OK";\n'
        "        } catch (Throwable t) {\n"
        '            return "ERR:" + t.getClass().getSimpleName() + ": " + t.getMessage();\n'
        "        }\n"
        "    }\n"
        "}\n",
        encoding="utf-8",
    )


def inject_db_picker(app_dir: Path, manifest_path: Path) -> None:
    """Register DbPickerActivity and generate Java SAF picker helpers for SQLite import/export."""
    manifest_text = manifest_path.read_text(encoding="utf-8")
    if "pl.piap.calibration.DbPickerActivity" not in manifest_text:
        activity_xml = (
            "        <activity\n"
            '            android:name="pl.piap.calibration.DbPickerActivity"\n'
            '            android:exported="false"\n'
            '            android:theme="@android:style/Theme.Translucent.NoTitleBar" />\n'
            "    </application>"
        )
        manifest_text = manifest_text.replace("</application>", activity_xml, 1)
        manifest_path.write_text(manifest_text, encoding="utf-8")

    java_dir = app_dir / "src" / "main" / "java" / "pl" / "piap" / "calibration"
    java_dir.mkdir(parents=True, exist_ok=True)

    (java_dir / "DbBridge.java").write_text(
        "package pl.piap.calibration;\n\n"
        "import android.app.Activity;\n"
        "import android.content.Context;\n"
        "import android.content.Intent;\n"
        "import java.util.concurrent.CountDownLatch;\n"
        "import java.util.concurrent.TimeUnit;\n"
        "import java.util.concurrent.atomic.AtomicBoolean;\n\n"
        "public final class DbBridge {\n"
        "    static final int MODE_IMPORT = 1;\n"
        "    static final int MODE_EXPORT = 2;\n"
        '    static final String EXTRA_MODE = "mode";\n'
        '    static final String EXTRA_SOURCE_PATH = "source_path";\n\n'
        "    private static final AtomicBoolean BUSY = new AtomicBoolean(false);\n"
        "    private static volatile CountDownLatch activeLatch;\n"
        "    private static volatile String activeResult;\n\n"
        "    private DbBridge() {}\n\n"
        "    public static String getFilesDir(Context context) {\n"
        "        return context.getFilesDir().getAbsolutePath();\n"
        "    }\n\n"
        "    public static String pickImportDb(Context context) {\n"
        "        return launchPicker(context, MODE_IMPORT, null);\n"
        "    }\n\n"
        "    public static String exportDb(Context context, String sourcePath) {\n"
        "        return launchPicker(context, MODE_EXPORT, sourcePath);\n"
        "    }\n\n"
        "    private static String launchPicker(Context context, int mode, String sourcePath) {\n"
        "        if (!BUSY.compareAndSet(false, true)) {\n"
        '            return "ERR:File picker is already open.";\n'
        "        }\n"
        "        CountDownLatch latch = new CountDownLatch(1);\n"
        "        activeResult = null;\n"
        "        activeLatch = latch;\n"
        "        try {\n"
        "            Intent intent = new Intent(context, DbPickerActivity.class);\n"
        "            intent.putExtra(EXTRA_MODE, mode);\n"
        "            if (sourcePath != null) {\n"
        "                intent.putExtra(EXTRA_SOURCE_PATH, sourcePath);\n"
        "            }\n"
        "            if (!(context instanceof Activity)) {\n"
        "                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);\n"
        "            }\n"
        "            context.startActivity(intent);\n"
        "            if (!latch.await(10, TimeUnit.MINUTES)) {\n"
        '                return "CANCELLED";\n'
        "            }\n"
        '            return activeResult != null ? activeResult : "CANCELLED";\n'
        "        } catch (Throwable t) {\n"
        '            return "ERR:" + t.getClass().getSimpleName() + ": " + t.getMessage();\n'
        "        } finally {\n"
        "            activeLatch = null;\n"
        "            BUSY.set(false);\n"
        "        }\n"
        "    }\n\n"
        "    static void completePicker(String value) {\n"
        "        activeResult = value;\n"
        "        CountDownLatch latch = activeLatch;\n"
        "        if (latch != null) {\n"
        "            latch.countDown();\n"
        "        }\n"
        "    }\n"
        "}\n",
        encoding="utf-8",
    )

    (java_dir / "DbPickerActivity.java").write_text(
        "package pl.piap.calibration;\n\n"
        "import android.app.Activity;\n"
        "import android.content.Intent;\n"
        "import android.net.Uri;\n"
        "import android.os.Bundle;\n"
        "import java.io.File;\n"
        "import java.io.FileInputStream;\n"
        "import java.io.FileOutputStream;\n"
        "import java.io.InputStream;\n"
        "import java.io.OutputStream;\n\n"
        "public final class DbPickerActivity extends Activity {\n"
        "    private static final int REQ_IMPORT = 1001;\n"
        "    private static final int REQ_EXPORT = 1002;\n\n"
        "    private int mode;\n"
        "    private String sourcePath;\n"
        "    private boolean resultDelivered;\n\n"
        "    @Override\n"
        "    protected void onCreate(Bundle savedInstanceState) {\n"
        "        super.onCreate(savedInstanceState);\n"
        "        Intent intent = getIntent();\n"
        "        mode = intent.getIntExtra(DbBridge.EXTRA_MODE, DbBridge.MODE_IMPORT);\n"
        "        sourcePath = intent.getStringExtra(DbBridge.EXTRA_SOURCE_PATH);\n"
        "        if (savedInstanceState != null) {\n"
        "            return;\n"
        "        }\n"
        "        try {\n"
        "            if (mode == DbBridge.MODE_EXPORT) {\n"
        "                Intent createIntent = new Intent(Intent.ACTION_CREATE_DOCUMENT);\n"
        "                createIntent.addCategory(Intent.CATEGORY_OPENABLE);\n"
        '                createIntent.setType("application/octet-stream");\n'
        '                createIntent.putExtra(Intent.EXTRA_TITLE, "wzorce.db");\n'
        "                startActivityForResult(createIntent, REQ_EXPORT);\n"
        "            } else {\n"
        "                Intent openIntent = new Intent(Intent.ACTION_OPEN_DOCUMENT);\n"
        "                openIntent.addCategory(Intent.CATEGORY_OPENABLE);\n"
        '                openIntent.setType("*/*");\n'
        "                startActivityForResult(openIntent, REQ_IMPORT);\n"
        "            }\n"
        "        } catch (Throwable t) {\n"
        '            deliverResult("ERR:" + t.getClass().getSimpleName() + ": " + t.getMessage());\n'
        "            finish();\n"
        "        }\n"
        "    }\n\n"
        "    @Override\n"
        "    protected void onActivityResult(int requestCode, int resultCode, Intent data) {\n"
        "        super.onActivityResult(requestCode, resultCode, data);\n"
        "        if (resultCode != RESULT_OK || data == null || data.getData() == null) {\n"
        '            deliverResult("CANCELLED");\n'
        "            finish();\n"
        "            return;\n"
        "        }\n"
        "        Uri uri = data.getData();\n"
        "        if (requestCode == REQ_IMPORT) {\n"
        "            try {\n"
        '                File cacheDir = new File(getCacheDir(), "imports");\n'
        "                if (!cacheDir.exists()) {\n"
        "                    cacheDir.mkdirs();\n"
        "                }\n"
        '                File outFile = new File(cacheDir, "picked-" + System.currentTimeMillis() + ".db");\n'
        "                try (InputStream in = getContentResolver().openInputStream(uri);\n"
        "                     OutputStream out = new FileOutputStream(outFile)) {\n"
        "                    if (in == null) {\n"
        '                        deliverResult("ERR:Could not open selected database stream.");\n'
        "                        finish();\n"
        "                        return;\n"
        "                    }\n"
        "                    copyStream(in, out);\n"
        "                }\n"
        '                deliverResult("OK:" + outFile.getAbsolutePath());\n'
        "            } catch (Throwable t) {\n"
        '                deliverResult("ERR:" + t.getClass().getSimpleName() + ": " + t.getMessage());\n'
        "            }\n"
        "        } else if (requestCode == REQ_EXPORT) {\n"
        "            try {\n"
        "                if (sourcePath == null) {\n"
        '                    deliverResult("ERR:Missing source database path for export.");\n'
        "                    finish();\n"
        "                    return;\n"
        "                }\n"
        "                try (InputStream in = new FileInputStream(new File(sourcePath));\n"
        "                     OutputStream out = getContentResolver().openOutputStream(uri)) {\n"
        "                    if (out == null) {\n"
        '                        deliverResult("ERR:Could not open destination file for export.");\n'
        "                        finish();\n"
        "                        return;\n"
        "                    }\n"
        "                    copyStream(in, out);\n"
        "                }\n"
        '                deliverResult("OK");\n'
        "            } catch (Throwable t) {\n"
        '                deliverResult("ERR:" + t.getClass().getSimpleName() + ": " + t.getMessage());\n'
        "            }\n"
        "        } else {\n"
        '            deliverResult("CANCELLED");\n'
        "        }\n"
        "        finish();\n"
        "    }\n\n"
        "    @Override\n"
        "    protected void onDestroy() {\n"
        "        super.onDestroy();\n"
        "        if (!resultDelivered && isFinishing()) {\n"
        '            deliverResult("CANCELLED");\n'
        "        }\n"
        "    }\n\n"
        "    private void deliverResult(String value) {\n"
        "        if (!resultDelivered) {\n"
        "            resultDelivered = true;\n"
        "            DbBridge.completePicker(value);\n"
        "        }\n"
        "    }\n\n"
        "    private static void copyStream(InputStream in, OutputStream out) throws Exception {\n"
        "        byte[] buf = new byte[8192];\n"
        "        int n;\n"
        "        while ((n = in.read(buf)) != -1) {\n"
        "            out.write(buf, 0, n);\n"
        "        }\n"
        "        out.flush();\n"
        "    }\n"
        "}\n",
        encoding="utf-8",
    )


def inject_proguard_keep_rules(app_dir: Path) -> None:
    """Prevent R8/ProGuard from stripping JNI-only classes and FileProvider."""
    keep_block = (
        "\n# Keep PIAP JNI bridge classes invoked from Rust\n"
        "-keep class pl.piap.calibration.** { *; }\n"
        "-keep class androidx.core.content.FileProvider { *; }\n"
    )
    pro_files = {app_dir / "proguard-rules.pro"}
    pro_files.update(app_dir.rglob("*.pro"))
    for pro_file in sorted(pro_files):
        existing = pro_file.read_text(encoding="utf-8") if pro_file.exists() else ""
        if "-keep class pl.piap.calibration.**" not in existing:
            pro_file.write_text(existing + keep_block, encoding="utf-8")

    for name in ("build.gradle.kts", "build.gradle"):
        gradle_file = app_dir / name
        if not gradle_file.exists():
            continue
        text = gradle_file.read_text(encoding="utf-8")
        if "proguard-rules.pro" in text:
            continue
        if name.endswith(".kts"):
            text = re.sub(
                r"(isMinifyEnabled\s*=\s*true)",
                r'\1\n            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")',
                text,
            )
        else:
            text = re.sub(
                r"(minifyEnabled\s+true)",
                r"\1\n            proguardFiles getDefaultProguardFile('proguard-android-optimize.txt'), 'proguard-rules.pro'",
                text,
            )
        gradle_file.write_text(text, encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(description="Inject PIAP Android launcher icons and version info.")
    parser.add_argument("--icon", type=Path, default=Path("assets/piap-icon.png"))
    parser.add_argument("--gradle-root", type=Path, required=True)
    parser.add_argument("--version-code", type=int, required=True)
    parser.add_argument("--version-name", type=str, required=True)
    parser.add_argument("--app-name", type=str, default="PIAP calibration")
    args = parser.parse_args()

    app_dir = find_app_dir(args.gradle_root)
    res_dir = app_dir / "src" / "main" / "res"
    manifest_path = app_dir / "src" / "main" / "AndroidManifest.xml"

    glyph = extract_p_glyph(args.icon)
    inject_icons(res_dir, glyph)
    patch_manifest(manifest_path)
    patch_app_name(res_dir, manifest_path, args.app_name)
    patch_gradle_version(app_dir, args.version_code, args.version_name)
    inject_self_updater(app_dir, res_dir, manifest_path)
    inject_db_picker(app_dir, manifest_path)
    inject_proguard_keep_rules(app_dir)
    print(
        f"Injected PIAP 'P' launcher icon, self-updater, DB picker, app_name='{args.app_name}', "
        f"and version {args.version_name} ({args.version_code}) into {app_dir}"
    )


if __name__ == "__main__":
    main()
