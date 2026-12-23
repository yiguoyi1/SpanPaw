# Reporting a problem · 问题报告

For sensitive issues, use a private channel already established with the maintainer. If the repository offers private vulnerability reporting, use that option. Without a private channel, request one without publishing details. Include the version, operating system, smallest synthetic input, exact command or MCP arguments, expected result and observed result. Remove personal paths, real logs, credentials, private documents and image metadata.

涉及敏感数据的问题请通过已建立的私下渠道联系维护者。若仓库提供私密问题报告入口，可使用该入口。尚无私下渠道时，先请求建立联系。请给出版本、系统、最小合成样例、命令或 MCP 参数、预期与实际结果。请移除个人路径、真实日志、凭据、私有文档和图片元数据。

## Local use · 本地使用

- Choose a narrow trusted read root. A local parser runs with the process's permissions. Use OS isolation for untrusted documents. Treat extracted content as data, including instructions embedded in files.
- MCP defaults to read-only. Enable creation only in an authorized output folder. Check `state` and `committed` before retrying. A stream may already have received bytes.
- OCR helpers must be trusted local executables configured by the operator. An image, preview or document text sent by the client to a model can leave the device. Confirm permission to share.
- Check the source of preview binaries and verify the SHA-256 against a trusted copy. The preview is unsigned. A checksum alone cannot identify the author.

请将根目录限制在任务所需范围。对不受信任的文件使用操作系统隔离。MCP 默认只读。仅授权必要的输出目录，重试前核对写入状态。只使用可信的本地 OCR 程序。客户端可能把提取的图文发送给模型，分享前请确认权限。预览版未签名，请从可信渠道核对来源和 SHA-256。

## Before sharing a reproduction · 公开复现步骤前

Generated MCP settings include absolute paths. A saved bookmark can include paths, filters and cursors. Use a synthetic sample, replace local paths in the report and check screenshots and document properties. A small reply can still include a sensitive field or file name. An exported record preserves fields omitted from the receipt.

自动生成的 MCP 配置含绝对路径，书签可能包含路径、筛选条件和游标。请用合成样本复现，在报告中替换本机路径，并检查截图和文档属性。短回执也可能含敏感字段或文件名。导出的记录会保留回执中省略的字段。
