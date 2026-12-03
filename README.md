# Chaos-Module-ResourceMonitor

通过宿主 `chaos_fs_read` 读取 NuttX procfs，独立解析并发布 CPU、用户堆内存和数据分区存储；不访问固件地址或私有结构。宿主负责 UI owner 线程、调用周期与停用，模块不创建定时器。

| 指标 | 输入契约 | 行为 |
|---|---|---|
| CPU | `/proc/cpuload` 的百分数字符串 | 内核已计算 busy 比率，首次采样即可发布，保留一位小数；精确 p67 AP 输出 CPU0 一行 |
| 内存 | `/proc/meminfo` 七个数字列 + heap 名称 | 精确选择行尾 `Umem`，前三列 total/used/free 为 bytes，转 KiB 发布 |
| 存储 | `/proc/fs/usage`：filesystem、total、used、available、mount | 各列独立解释 B/K/M/G/T（1024进制），优先 `/data` 挂载，否则 `/` |

没有沿用 Linux jiffy/MemAvailable 假设。数据错误、缺失、截断或容量关系无效时仅使对应指标失效，不回填旧值或伪造测量。

采样通过 `chaos_resource_publish_v1` 发布：CPU 单位为 0.1%，其余为 KiB；CPU -1 或容量总量0表示不可用。该接口是 P1 静态宿主契约，不代表动态加载门禁已通过。`chaos_module_init` 清除旧样本，`chaos_module_tick` 一次读三个文件。模块仍由主仓构建并静态链接，独立 rlib 的外部符号由宿主提供。

主机测试（无第三方依赖）：

```sh
rustc --edition=2021 --test src/lib.rs -o /tmp/chaos-resource-tests
/tmp/chaos-resource-tests
```

测试覆盖真实格式样例、首次填充、失败失效、其他 heap/挂载点、单位和溢出；输入格式已由精确固件静态核实，真机读数准确性/性能仍待复测。旧版仅用于行为规格研究，未复制实现；主仓 PROVENANCE 记录接触范围。
