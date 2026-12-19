# Chaos-Module-ResourceMonitor

资源监测 0.3.0 由 Chaos Core 作为 Cube 功能包加载。模块在激活时自行注册 CPU、内存和存储三张主页卡片，声明标题、顺序、进度条与刷新回调。Core 使用强制依赖的 Chaos-UI-Components 渲染这些注册项，不再预留业务卡片。首页离开或息屏时停止采样，停用成功后卡片移除、工具区前移。停用失败保留注册和显示。同次启动重新投递可恢复读数，设置目录由宿主保留。

模块使用 Chaos Core SDK 的 CBA1 可选主页扩展 `HomeHostApi`，核对表长至少28字节后调用 `register_home_cards`。每项定义、标题及回调均由本模块提供；读数格式化同样在本模块，只在首页刷新时读取宿主提供的 CPU、用户内存与数据分区输入。旧24字节采样宿主被拒绝，不回退到固定占位卡片。P67 与 N67 使用同一业务源码并分别构建。

在支持该扩展的 Chaos Core 源码目录执行，目标可选 `p67-3.101.043`、`p67-4.103.053` 或 `n67-3.1.190`。

```sh
module=modules/Chaos-Module-ResourceMonitor
target=p67-3.101.043
out=build/$target/resource-cube
python "$module/cube/make_icon.py" "$out/icon.bin"
python -m toolchain.cube_authoring --target "$target" --source "$module/src/lib.rs" \
  --manifest "$module/cube/manifest.json" --icon "$out/icon.bin" --output "$out/resource_monitor.cube"
python build.py --target "$target" --approve-cube "$out/resource_monitor.cube"
```

同步器投递 `dist/<target>/cube-intake/resource_monitor.cube`。主机与 ARM 验证按 Core 路线图登记。`cube` Cargo feature 引用独立版本的 chaos-sdk；独立 Cargo 使用本地SDK时通过 patch.crates-io 配置路径，Core authoring 自动传入当前SDK。

## 迁移前的静态宿主

通过宿主 `chaos_fs_read` 读取 NuttX procfs，独立解析并发布 CPU、用户堆内存和数据分区存储；不访问固件地址或私有结构。宿主负责 UI owner 线程、调用周期与停用，模块不创建定时器。

| 指标 | 输入契约 | 行为 |
|---|---|---|
| CPU | `/proc/cpuload` 的百分数字符串 | 内核已计算 busy 比率，首次采样即可发布，保留一位小数；精确 p67 AP 输出 CPU0 一行 |
| 内存 | `/proc/meminfo`：七个数字列 + heap 名称，或 `heap:` + 六列，含 maxused/maxfree 表头时为七列 | 精确选择 `Umem`，total/used/free 为 bytes，转 KiB 发布；p67 / n67 已核实，第三种格式见 P65 3.100.031 Mirage 的实际输出 |
| 存储 | `/proc/fs/usage`：filesystem、total、used、available、mount | 各列独立解释 B/K/M/G/T（1024进制），优先 `/data` 挂载，否则 `/` |

没有沿用 Linux jiffy/MemAvailable 假设。数据错误、缺失、截断或容量关系无效时仅使对应指标失效，不回填旧值或伪造测量。

采样通过 `chaos_resource_publish_v1` 发布：CPU 单位为 0.1%，其余为 KiB；CPU -1 或容量总量0表示不可用。该接口是 P1 静态宿主契约，不代表动态加载门禁已通过。`chaos_module_init` 清除旧样本，`chaos_module_tick` 一次读三个文件。模块仍由主仓构建并静态链接，独立 rlib 的外部符号由宿主提供。

主机测试（无第三方依赖）：

```sh
rustc --edition=2021 --test src/lib.rs -o /tmp/chaos-resource-tests
/tmp/chaos-resource-tests
```

测试覆盖真实格式样例、首次填充、失败失效、其他 heap/挂载点、单位和溢出；输入格式已由精确固件静态核实，真机读数准确性/性能仍待复测。旧版仅用于行为规格研究，未复制实现；主仓 PROVENANCE 记录接触范围。

2026-12-04：修复 N67 3.1.190 内存未识别。其行格式为 `Umem: total used free largest nused nfree`，原先只支持行尾堆名而漏掉用户堆。现在按格式解析，不按机型分支；Kmem、img_cache、缺列、非法数字或无效容量不会作为用户内存发布。6项独立Rust测试覆盖两种格式、采样发布及读失败/坏内存样本失效。主仓另有 `tests/run_n67_memory_checks.py <exact AP>`，执行固件procfs读取指令并验证编译模块到主页的链路；统计输入及部分固件服务为模型，不是真机测量。


Core支持从本仓`cube/build.toml`发现Cube构建源和目标。主仓使用
`python3 build.py --target p67-3.101.043 --approve-cube all`编译所有兼容官方模块；
`python3 build.py --all --approve-cube all`按各自目标分别编译。无需外部Cube工具仓。
构建要求子仓工作树清洁并匹配主仓gitlink；产物、源提交和排除项记录在Core构建报告中。

P65 3.100.031 手动构建使用 `manual-home` 暴露同一套 C ABI 注册、读取和停用回调，由手动宿主提供 panic handler。仅在 `module.toml` 的 manual_home 目标启用，未开放 P65 独立 Cube 安装。
