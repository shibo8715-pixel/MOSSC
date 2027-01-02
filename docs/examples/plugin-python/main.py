"""MOSSC Python 工具插件最小示例。

安装方式：MOSSC 左侧栏「工具插件」→ 安装插件 → 选择本文件夹。
运行方式：点击侧栏“打开数据目录”按钮；输出写入 <数据根>/logs/plugin-py-example.log。
"""

import os
import sys
from pathlib import Path


def main() -> int:
    root = os.environ.get("MOSSC_DATA_ROOT", "")
    print("MOSSC plugin API:", os.environ.get("MOSSC_PLUGIN_API", "?"))
    print("插件目录:", os.environ.get("MOSSC_PLUGIN_DIR", ""))
    print("数据根目录:", root)
    print("游戏目录:", os.environ.get("MOSSC_GAME_DIR", ""))
    print("模组目录:", os.environ.get("MOSSC_MODS_DIR", ""))
    print("当前配置档:", os.environ.get("MOSSC_PROFILE", ""))
    print("选中的可执行程序:", os.environ.get("MOSSC_SELECTED_EXECUTABLE", ""))

    # 示例：只读检查数据根目录。这里可以替换成你自己的工具逻辑。
    if root and Path(root).is_dir():
        entries = sorted(p.name for p in Path(root).iterdir())
        print(f"根目录条目数: {len(entries)}")
        for name in entries[:20]:
            print(" -", name)
    else:
        print("未找到有效的数据根目录")
    return 0


if __name__ == "__main__":
    sys.exit(main())