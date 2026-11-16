"""Losslessly compress generated .dev preview BMPs; never traverse tools/data/references."""
from pathlib import Path
from PIL import Image
import json

root = Path(__file__).resolve().parents[1]
dev = root / '.dev'
prefixes = ('configuration-', 'controls-', 'dashboard-', 'dns-cache-',
            'file-editor-', 'layout-', 'logs-', 'menu-regression', 'mitm-',
            'package-preview-', 'package-proxy-', 'perf-', 'picker-', 'preview',
            'proxy-large-', 'proxy-review', 'release-menu-', 'release-preview',
            'release-mitm-', 'release-v', 'request-preview-', 'scrollbar-preview-',
            'summary-', 'traffic-ui-', 'upload-preview-', 'visual-')
report = {'converted': 0, 'before_bytes': 0, 'after_bytes': 0, 'skipped': []}
for folder in sorted(dev.iterdir()):
    if not folder.is_dir() or folder.is_symlink() or not folder.name.startswith(prefixes):
        continue
    # Generated frames are directly in each preview folder; no recursive deletion.
    for path in sorted(folder.glob('*.bmp')):
        if path.is_symlink():
            continue
        dest = path.with_suffix('.png')
        temp = path.with_suffix('.png.tmp')
        try:
            with Image.open(path) as source:
                pixels = source.convert('RGB')
                if dest.exists():
                    with Image.open(dest) as existing:
                        if existing.size != pixels.size or existing.convert('RGB').tobytes() != pixels.tobytes():
                            report['skipped'].append(str(path.relative_to(root)))
                            continue
                else:
                    pixels.save(temp, format='PNG', compress_level=3)
                    with Image.open(temp) as checked:
                        if checked.size != pixels.size or checked.convert('RGB').tobytes() != pixels.tobytes():
                            raise ValueError('pixel verification failed')
                    temp.replace(dest)
            size = path.stat().st_size
            path.unlink()
            report['converted'] += 1
            report['before_bytes'] += size
            report['after_bytes'] += dest.stat().st_size
        except Exception as error:
            report['skipped'].append(f'{path.relative_to(root)}: {type(error).__name__}')
            if temp.exists():
                temp.unlink()
    if report['converted']:
        print(json.dumps({k:v for k,v in report.items() if k!='skipped'}), flush=True)
(dev / 'preview-compression-20261116.json').write_text(json.dumps(report, indent=2), encoding='utf-8')
print(json.dumps(report), flush=True)
