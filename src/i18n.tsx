import { createContext, useContext, useState, type ReactNode } from "react";

export type Lang = "zh" | "en";

const dict: Record<Lang, Dict> = {
  zh: {
    appTitle: "应用网络行为",
    tabDetail: "应用详情",
    tabSankey: "流量流向",
    tabMap: "连接地图",
    today: "今天",
    last3d: "近3天",
    last7d: "近7天",
    trend: "流量趋势",
    noHistory: "暂无历史数据",
    collecting: (n: number) => `采集中 · ${n} 事件`,
    notStarted: "采集未启动",
    processes: (n: number) => `联网进程 (${n})`,
    waiting: "等待网络活动…",
    connecting: "连接中",
    totalUp: "总上行",
    totalDown: "总下行",
    connections: "连接数",
    processCount: "联网进程",
    selectHint: "选择左侧进程查看连接与流量详情",
    dataSource: "NetScope · 数据源：Microsoft-Windows-Kernel-Network ETW",
    upData: "上行数据",
    downData: "下行数据",
    connDetail: "连接明细",
    colEndpoint: "远端地址 / 域名",
    colLocation: "归属地",
    colUp: "上行",
    colDown: "下行",
    noConn: "无连接记录",
    sankeyTitle: "流量流向 · 进程 → 服务器 → 归属地",
    otherProcesses: "其他进程",
    unknownLocation: "未知归属地",
    flowLocations: "归属地分布",
    flowEndpoints: "服务器连接",
    flow: "流量",
    mapTitle: (n: number) => `连接归属地分布 · ${n} 个可定位端点`,
    mapEmpty: "暂无可定位的连接（等待解析归属地）",
    langLabel: "语言",
    zhName: "中文",
    enName: "EN",
    block: "阻止联网",
    unblock: "解除阻止",
    blockConfirm: (name: string) => `确定要阻止 ${name} 联网吗？`,
    blocked: "已阻止",
    blockFailed: "操作失败（需要管理员权限）",
    blockedBanner: "该程序已被防火墙阻止",
    themeDark: "深色",
    themeLight: "浅色",
    sortBy: "排序",
    sortName: "名称",
    sortTraffic: "流量",
    sortDownload: "下载",
    sortUpload: "上传",
    sortTotal: "总流量",
    sortAsc: "升序",
    sortDesc: "降序",
    themeLabel: "主题",
    colTime: "时间",
    sortHint: "点击列名排序",
    colName: "名称/域名",
    colState: "状态",
    stConnecting: "连接中",
    stEstablished: "已连接",
    stClosed: "已断开",
    stUdp: "UDP",
    stUnknown: "未知",
    geoLoaded: "归属地库已加载",
    geoMissing: "归属地库未加载",
    importGeo: "更新 IP 库",
    geoUpdated: "IP 库更新成功",
    geoUpdateHint: "选择 ip2region_v4.xdb 文件（不随安装包分发）",
    settings: "设置",
    settingsTitle: "设置",
    geoSection: "归属地数据库",
    geoSectionDesc: "点“安装更新”从默认源自动下载最新版；也可手动选择本地 xdb 文件导入。",
    geoInstall: "安装更新（自动下载）",
    geoManualUpdate: "手动更新（选择文件）",
    geoInstalling: "正在从默认源下载最新版…",
    geoUpdateOk: "IP 库更新成功",
    geoUpdateFailed: "IP 库更新失败",
    geoProgress: (pct: number) => `正在下载… ${pct}%`,
    errFileNotFound: "文件不存在",
    errBadFormat: "文件不是有效的 xdb 格式",
    errNetwork: "网络错误，请检查网络或代理",
    errHttp: "服务器返回错误",
    errTooSmall: "下载的文件不完整",
    errIo: "文件读写失败",
    errLoadFailed: "数据库加载失败，请改用手动更新",
    errNoFile: "应用数据目录中没有数据库文件，请先安装",
    errUnknown: "未知错误",
    geoRemove: "移除 IP 库",
    geoLoad: "手动加载",
    geoUnloaded: "未加载",
    geoLoadedState: "已加载",
    geoFilePresent: "文件已存在",
    geoFileAbsent: "文件不存在",
    geoSize: "大小",
    geoPath: "路径",
    geoInstallConfirm: "手动更新会用所选文件覆盖现有数据库，继续吗？",
    geoRemoveConfirm: "确定移除 IP 库？移除后归属地将无法显示。",
    geoLoadedOk: "加载成功",
    geoRemoved: "已移除",
    geoNoFile: "应用数据目录中没有数据库文件",
    backToMain: "返回主界面",
    downloadHint: "可从 lionsoul2014/ip2region 下载 ip2region_v4.xdb",
    firewallSection: "防火墙规则",
    firewallDesc: "已被阻止联网的程序。解除后规则将被删除。",
    firewallEmpty: "暂无已阻止的程序",
    unblockRule: "解除",
    unblockRuleConfirm: "确定解除该程序的阻止规则吗？",
    ruleRemoved: "已解除阻止",
    startupSection: "启动选项",
    autoStart: "开机自启动",
    autoStartDesc: "登录 Windows 后自动运行 NetScope",
    speedUp: "上行速度",
    speedDown: "下行速度",
    searchProc: "搜索进程…",
    searchConn: "搜索域名/IP/归属地…",
    noMatch: "无匹配结果",
    procTrend: "本进程流量趋势",
    retentionSection: "数据保留",
    retentionDesc: "自动清理超过指定天数的历史流量明细。",
    retentionDays: "保留天数",
    retentionForever: "永久保留",
    retentionSet: "设置",
    retentionSaved: "已保存",
    retentionDaysUnit: "天",
    dbSection: "数据库",
    dbSize: "文件大小",
    dbSamples: "流量记录数",
    dbSpan: "时间跨度",
    dbPath: "文件路径",
    dbDays: (n: number) => `${n} 天`,
    onlineProcesses: "在线进程",
    historyProcesses: "历史进程",
    connHistory: "历史连接",
    liveConnections: "当前连接",
    avgDuration: "平均时长",
    maxDuration: "最长时长",
    connCount: "连接数",
    lastActive: "最后活跃",
    noHistoryData: "暂无历史数据",
    tabPower: "资源统计",
    powerTitle: "进程资源占用",
    cpuTime: "CPU 总时长",
    cpuCores: "当前核心数",
    memNow: "当前内存",
    memIntegral: "内存占用积分",
    memIntegralUnit: "MB·秒",
    coresChart: "CPU 核心数曲线",
    memChart: "内存曲线",
    integralChart: "内存积分曲线",
    allProcesses: "全部进程",
    noPowerData: "暂无资源数据",
    selectPowerHint: "选择左侧进程查看 CPU 与内存统计",
    avgCores: "平均核心数",
    avgMem: "平均内存",
  },
  en: {
    appTitle: "Application Network Activity",
    tabDetail: "Details",
    tabSankey: "Flow",
    tabMap: "Map",
    today: "Today",
    last3d: "3 days",
    last7d: "7 days",
    trend: "Traffic Trend",
    noHistory: "No historical data",
    collecting: (n: number) => `Collecting · ${n} events`,
    notStarted: "Collector not started",
    processes: (n: number) => `Processes (${n})`,
    waiting: "Waiting for network activity…",
    connecting: "Connecting",
    totalUp: "Total Upload",
    totalDown: "Total Download",
    connections: "Connections",
    processCount: "Processes",
    selectHint: "Select a process on the left to view connections and traffic",
    dataSource: "NetScope · Source: Microsoft-Windows-Kernel-Network ETW",
    upData: "Uploaded",
    downData: "Downloaded",
    connDetail: "Connections",
    colEndpoint: "Remote / Domain",
    colLocation: "Location",
    colUp: "Up",
    colDown: "Down",
    noConn: "No connections",
    sankeyTitle: "Traffic Flow · Process → Server → Location",
    otherProcesses: "Other processes",
    unknownLocation: "Unknown location",
    flowLocations: "Locations",
    flowEndpoints: "Server Connections",
    flow: "Traffic",
    mapTitle: (n: number) => `Connection Locations · ${n} pinpointed endpoints`,
    mapEmpty: "No locatable connections yet (waiting for geo resolution)",
    langLabel: "Language",
    zhName: "中文",
    enName: "EN",
    block: "Block",
    unblock: "Unblock",
    blockConfirm: (name: string) => `Block network access for ${name}?`,
    blocked: "Blocked",
    blockFailed: "Operation failed (admin required)",
    blockedBanner: "This program is blocked by the firewall",
    themeDark: "Dark",
    themeLight: "Light",
    sortBy: "Sort",
    sortName: "Name",
    sortTraffic: "Traffic",
    sortDownload: "Download",
    sortUpload: "Upload",
    sortTotal: "Total",
    sortAsc: "Ascending",
    sortDesc: "Descending",
    themeLabel: "Theme",
    colTime: "Time",
    sortHint: "Click column to sort",
    colName: "Name / Domain",
    colState: "State",
    stConnecting: "Connecting",
    stEstablished: "Established",
    stClosed: "Closed",
    stUdp: "UDP",
    stUnknown: "Unknown",
    geoLoaded: "GeoIP database loaded",
    geoMissing: "GeoIP database not loaded",
    importGeo: "Update IP DB",
    geoUpdated: "IP database updated",
    geoUpdateHint: "Select ip2region_v4.xdb (not bundled with installer)",
    settings: "Settings",
    settingsTitle: "Settings",
    geoSection: "GeoIP Database",
    geoSectionDesc: "Click Install Update to auto-download the latest from the default source, or pick a local xdb manually.",
    geoInstall: "Install Update (auto download)",
    geoManualUpdate: "Manual Update (choose file)",
    geoInstalling: "Downloading the latest from the default source…",
    geoUpdateOk: "IP database updated successfully",
    geoUpdateFailed: "IP database update failed",
    geoProgress: (pct: number) => `Downloading… ${pct}%`,
    errFileNotFound: "File not found",
    errBadFormat: "Not a valid xdb file",
    errNetwork: "Network error, check your connection or proxy",
    errHttp: "Server returned an error",
    errTooSmall: "Downloaded file is incomplete",
    errIo: "File read/write failed",
    errLoadFailed: "Failed to load database, try manual update",
    errNoFile: "No database file in app data, install first",
    errUnknown: "Unknown error",
    geoRemove: "Remove IP DB",
    geoLoad: "Reload",
    geoUnloaded: "Not loaded",
    geoLoadedState: "Loaded",
    geoFilePresent: "File present",
    geoFileAbsent: "No file",
    geoSize: "Size",
    geoPath: "Path",
    geoInstallConfirm: "Manual update will overwrite the existing database. Continue?",
    geoRemoveConfirm: "Remove the IP database? Location info will no longer be shown.",
    geoLoadedOk: "Loaded successfully",
    geoRemoved: "Removed",
    geoNoFile: "No database file in app data directory",
    backToMain: "Back to main",
    downloadHint: "Download ip2region_v4.xdb from lionsoul2014/ip2region",
    firewallSection: "Firewall Rules",
    firewallDesc: "Programs blocked from network access. Removing a rule unblocks the program.",
    firewallEmpty: "No blocked programs",
    unblockRule: "Unblock",
    unblockRuleConfirm: "Remove this block rule?",
    ruleRemoved: "Rule removed",
    startupSection: "Startup",
    autoStart: "Start on Windows login",
    autoStartDesc: "Run NetScope automatically after you log in",
    speedUp: "Upload speed",
    speedDown: "Download speed",
    searchProc: "Search processes…",
    searchConn: "Search domain / IP / location…",
    noMatch: "No matches",
    procTrend: "Process traffic trend",
    retentionSection: "Data Retention",
    retentionDesc: "Automatically purge traffic history older than the chosen number of days.",
    retentionDays: "Keep for",
    retentionForever: "Forever",
    retentionSet: "Apply",
    retentionSaved: "Saved",
    retentionDaysUnit: "days",
    dbSection: "Database",
    dbSize: "File size",
    dbSamples: "Traffic records",
    dbSpan: "Time span",
    dbPath: "File path",
    dbDays: (n: number) => `${n} days`,
    onlineProcesses: "Online",
    historyProcesses: "History",
    connHistory: "Connection History",
    liveConnections: "Live Connections",
    avgDuration: "Avg Duration",
    maxDuration: "Max Duration",
    connCount: "Connections",
    lastActive: "Last Active",
    noHistoryData: "No historical data",
    tabPower: "Resources",
    powerTitle: "Process Resource Usage",
    cpuTime: "CPU Total Time",
    cpuCores: "Current Cores",
    memNow: "Current Memory",
    memIntegral: "Memory Integral",
    memIntegralUnit: "MB·s",
    coresChart: "CPU Cores Curve",
    memChart: "Memory Curve",
    integralChart: "Memory Integral Curve",
    allProcesses: "All Processes",
    noPowerData: "No resource data",
    selectPowerHint: "Select a process to view CPU and memory stats",
    avgCores: "Avg Cores",
    avgMem: "Avg Memory",
  },
};

export type Dict = {
  appTitle: string;
  tabDetail: string;
  tabSankey: string;
  tabMap: string;
  today: string;
  last3d: string;
  last7d: string;
  trend: string;
  noHistory: string;
  collecting: (n: number) => string;
  notStarted: string;
  processes: (n: number) => string;
  waiting: string;
  connecting: string;
  totalUp: string;
  totalDown: string;
  connections: string;
  processCount: string;
  selectHint: string;
  dataSource: string;
  upData: string;
  downData: string;
  connDetail: string;
  colEndpoint: string;
  colLocation: string;
  colUp: string;
  colDown: string;
  noConn: string;
  sankeyTitle: string;
  otherProcesses: string;
  unknownLocation: string;
  flowLocations: string;
  flowEndpoints: string;
  flow: string;
  mapTitle: (n: number) => string;
  mapEmpty: string;
  langLabel: string;
  zhName: string;
  enName: string;
  block: string;
  unblock: string;
  blockConfirm: (name: string) => string;
  blocked: string;
  blockFailed: string;
  blockedBanner: string;
  themeDark: string;
  themeLight: string;
  sortBy: string;
  sortName: string;
  sortTraffic: string;
  sortDownload: string;
  sortUpload: string;
  sortTotal: string;
  sortAsc: string;
  sortDesc: string;
  themeLabel: string;
  colTime: string;
  sortHint: string;
  colName: string;
  colState: string;
  stConnecting: string;
  stEstablished: string;
  stClosed: string;
  stUdp: string;
  stUnknown: string;
  geoLoaded: string;
  geoMissing: string;
  importGeo: string;
  geoUpdated: string;
  geoUpdateHint: string;
  settings: string;
  settingsTitle: string;
  geoSection: string;
  geoSectionDesc: string;
  geoInstall: string;
  geoManualUpdate: string;
  geoInstalling: string;
  geoUpdateOk: string;
  geoUpdateFailed: string;
  geoProgress: (pct: number) => string;
  errFileNotFound: string;
  errBadFormat: string;
  errNetwork: string;
  errHttp: string;
  errTooSmall: string;
  errIo: string;
  errLoadFailed: string;
  errNoFile: string;
  errUnknown: string;
  geoRemove: string;
  geoLoad: string;
  geoUnloaded: string;
  geoLoadedState: string;
  geoFilePresent: string;
  geoFileAbsent: string;
  geoSize: string;
  geoPath: string;
  geoInstallConfirm: string;
  geoRemoveConfirm: string;
  geoLoadedOk: string;
  geoRemoved: string;
  geoNoFile: string;
  backToMain: string;
  downloadHint: string;
  firewallSection: string;
  firewallDesc: string;
  firewallEmpty: string;
  unblockRule: string;
  unblockRuleConfirm: string;
  ruleRemoved: string;
  startupSection: string;
  autoStart: string;
  autoStartDesc: string;
  speedUp: string;
  speedDown: string;
  searchProc: string;
  searchConn: string;
  noMatch: string;
  procTrend: string;
  retentionSection: string;
  retentionDesc: string;
  retentionDays: string;
  retentionForever: string;
  retentionSet: string;
  retentionSaved: string;
  retentionDaysUnit: string;
  dbSection: string;
  dbSize: string;
  dbSamples: string;
  dbSpan: string;
  dbPath: string;
  dbDays: (n: number) => string;
  onlineProcesses: string;
  historyProcesses: string;
  connHistory: string;
  liveConnections: string;
  avgDuration: string;
  maxDuration: string;
  connCount: string;
  lastActive: string;
  noHistoryData: string;
  tabPower: string;
  powerTitle: string;
  cpuTime: string;
  cpuCores: string;
  memNow: string;
  memIntegral: string;
  memIntegralUnit: string;
  coresChart: string;
  memChart: string;
  integralChart: string;
  allProcesses: string;
  noPowerData: string;
  selectPowerHint: string;
  avgCores: string;
  avgMem: string;
};

type Ctx = { lang: Lang; setLang: (l: Lang) => void; t: Dict };
const I18nContext = createContext<Ctx>(null as unknown as Ctx);

export function I18nProvider({ children }: { children: ReactNode }) {
  const [lang, setLangState] = useState<Lang>(() => {
    const saved = localStorage.getItem("netscope-lang");
    return saved === "en" ? "en" : "zh";
  });

  const setLang = (l: Lang) => {
    setLangState(l);
    localStorage.setItem("netscope-lang", l);
  };

  return (
    <I18nContext.Provider value={{ lang, setLang, t: dict[lang] }}>
      {children}
    </I18nContext.Provider>
  );
}

export function useI18n() {
  return useContext(I18nContext);
}
