#!/usr/bin/env python3
"""DevPilot — Linux development environment manager (preview)."""
from __future__ import annotations
import json, os, re, shlex, shutil, subprocess, threading, uuid, zipfile
from pathlib import Path
from urllib.parse import urlparse
from datetime import datetime
import tkinter as tk
from tkinter import ttk, messagebox, filedialog

APP_VERSION="0.5.3-preview"
HOME=Path.home()
APP_DIR=HOME/".config/linux-work-setup"
CONFIG_FILE=APP_DIR/"config.json"
PROFILE_DIR=APP_DIR/"git-profiles"
BACKUP_DIR=HOME/".local/share/linux-work-setup/backups"
GIT_BEGIN="# >>> Linux Work Setup managed Git profiles >>>"
GIT_END="# <<< Linux Work Setup managed Git profiles <<<"
SSH_BEGIN="# >>> Linux Work Setup managed SSH aliases >>>"
SSH_END="# <<< Linux Work Setup managed SSH aliases <<<"

GROUPS={
"Essentials":["git","curl","wget","build-essential","ca-certificates","gnupg","unzip"],
"PHP / Laravel":["php","php-cli","php-common","php-mysql","php-xml","php-curl","php-mbstring","php-zip","composer"],
"Python / FastAPI / AI":["python3","python3-pip","python3-venv","python3-dev","pipx"],
"Node.js":["nodejs","npm"],"Database clients":["mysql-client","sqlite3","postgresql-client"],
"Docker":["docker.io","docker-compose-v2"],"Utilities":["htop","tree","jq","openssh-client"]}

DATABASE_SERVERS=[
    {"id":"mysql","name":"MySQL Server","package":"mysql-server","service":"mysql","port":3306,"conflicts":["mariadb"]},
    {"id":"mariadb","name":"MariaDB Server","package":"mariadb-server","service":"mariadb","port":3306,"conflicts":["mysql"]},
    {"id":"postgresql","name":"PostgreSQL Server","package":"postgresql","service":"postgresql","port":5432,"conflicts":[]},
    {"id":"redis","name":"Redis Server","package":"redis-server","service":"redis-server","port":6379,"conflicts":[]},
]

# Official user-level installers for terminal coding agents.
AI_AGENTS=[
    {"id":"opencode","name":"OpenCode CLI","command":"opencode","install_command":"curl -fsSL https://opencode.ai/v2/install | bash","docs":"https://opencode.ai/docs/"},
    {"id":"claude","name":"Claude Code","command":"claude","install_command":"curl -fsSL https://claude.ai/install.sh | bash","docs":"https://code.claude.com/docs/en/getting-started"},
    {"id":"codex","name":"OpenAI Codex CLI","command":"codex","install_command":"curl -fsSL https://chatgpt.com/codex/install.sh | sh","docs":"https://learn.chatgpt.com/docs/cli"},
    {"id":"copilot","name":"GitHub Copilot CLI","command":"copilot","install_command":"curl -fsSL https://gh.io/copilot-install | bash","docs":"https://docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/install-copilot-cli"},
]


def run(args, timeout=20):
    return subprocess.run(args,capture_output=True,text=True,timeout=timeout,check=False)

def atomic_write(path:Path, content:str, mode=0o600):
    path.parent.mkdir(parents=True,exist_ok=True)
    tmp=path.with_name(path.name+".lws-tmp")
    fd=os.open(tmp,os.O_WRONLY|os.O_CREAT|os.O_TRUNC,mode)
    with os.fdopen(fd,"w",encoding="utf-8") as f:
        f.write(content); f.flush(); os.fsync(f.fileno())
    os.replace(tmp,path)
    try: os.chmod(path,mode)
    except OSError: pass

class Config:
    def __init__(self):
        self.data={"schema_version":2,"settings":{"workspace_root":str(HOME/"Projects")},
                   "workspaces":[],"git_profiles":[]}
        if CONFIG_FILE.exists():
            loaded=json.loads(CONFIG_FILE.read_text(encoding="utf-8"))
            if loaded.get("schema_version") not in (1,2): raise RuntimeError("Unsupported config schema.")
            self.data.update(loaded); self.data["schema_version"]=2
            self.data.setdefault("workspaces",[]); self.data.setdefault("git_profiles",[])
            self.data.setdefault("settings",{}).setdefault("workspace_root",str(HOME/"Projects"))
    def save(self): atomic_write(CONFIG_FILE,json.dumps(self.data,indent=2,ensure_ascii=False))

class SafeConfigEditor:
    @staticmethod
    def replace_block(path, begin, end, block):
        path=Path(path); old=path.read_text(encoding="utf-8") if path.exists() else ""
        if (begin in old) != (end in old):
            raise RuntimeError(f"Conflict detected in {path}: only one managed marker exists. File left unchanged.")
        if begin in old:
            start=old.index(begin); finish=old.index(end,start)+len(end)
            updated=old[:start]+block+old[finish:]
        else:
            updated=old.rstrip()+"\n\n"+block+"\n" if old.strip() else block+"\n"
        atomic_write(path,updated,0o600 if path.name=="config" and path.parent.name==".ssh" else 0o600 if path.name==".gitconfig" else 0o644)

class Backup:
    TARGETS=[".gitconfig",".ssh/config",".bashrc",".zshrc"]
    def create(self, extra_files=()):
        dest=BACKUP_DIR/datetime.now().strftime("%Y%m%d-%H%M%S-%f")
        dest.mkdir(parents=True,exist_ok=False)
        items=[]
        for rel in self.TARGETS+[".config/linux-work-setup/config.json"]:
            src=HOME/rel; item={"path":rel,"exists":src.is_file(),"copied":False}
            if src.is_file():
                out=dest/rel; out.parent.mkdir(parents=True,exist_ok=True); shutil.copy2(src,out); item["copied"]=True
                item["backup_path"]=str(out.relative_to(dest))
            items.append(item)
        for index, extra in enumerate(extra_files):
            src=Path(extra).expanduser().resolve()
            item={"path":str(src),"exists":src.is_file(),"copied":False}
            if src.is_file():
                out=dest/"extra"/f"{index}-{src.name}"
                out.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(src,out)
                item["copied"]=True;item["backup_path"]=str(out.relative_to(dest))
            items.append(item)
        atomic_write(dest/"manifest.json",json.dumps({"items":items},indent=2))
        try:
            os.chmod(dest,0o700)
            for f in dest.rglob("*"):
                if f.is_file(): os.chmod(f,0o600)
        except OSError: pass
        return dest

MIGRATION_FORMAT="devpilot-workstation"
MIGRATION_VERSION=1
MIGRATION_CONFIG=".config/linux-work-setup/config.json"
MIGRATION_PROFILE_DIR=".config/linux-work-setup/git-profiles"
MIGRATION_FILES=[MIGRATION_CONFIG,".gitconfig",".ssh/config",".config/opencode/opencode.json",".claude/settings.json",".codex/config.toml",".config/rtk/config.toml"]
MIGRATION_SKIP_DIRS={"node_modules","vendor",".venv","venv","__pycache__",".pytest_cache",".mypy_cache",".ruff_cache","dist","build","coverage",".next",".nuxt"}
MIGRATION_SKIP_NAMES={".env",".env.local",".env.production",".env.development","id_rsa","id_ed25519","id_ecdsa","id_dsa","credentials","credentials.json",".git-credentials",".netrc",".pgpass"}
MIGRATION_SKIP_SUFFIXES={".pem",".key",".p12",".pfx",".sqlite-wal",".sqlite-shm"}
MIGRATION_ENV_TEMPLATES={".env.example",".env.sample",".env.template",".env.dist"}
MIGRATION_REDACTED="<redacted by DevPilot>"
MIGRATION_MAX_ENTRIES=500_000
MIGRATION_MAX_BYTES=20*1024**3
_SENSITIVE_WORDS=("token","secret","password","passwd","apikey","accesskey","authorization","credential","privatekey","bearer")


def _is_sensitive_key(key):
    normalized=re.sub(r"[^a-z0-9]","",str(key).lower())
    return any(word in normalized for word in _SENSITIVE_WORDS)


def _replace_home_in_text(text, old_home, new_home):
    """Replace a home-directory prefix only where it is a whole path component."""
    if not old_home or old_home==new_home:return text
    return re.sub(re.escape(old_home)+r"(?=/|$|[\s\"'`;:,)\]}])",lambda _m:new_home,text)


def _rewrite_home_paths(value, old_home, new_home):
    if isinstance(value,str):return _replace_home_in_text(value,old_home,new_home)
    if isinstance(value,list):return [_rewrite_home_paths(item,old_home,new_home) for item in value]
    if isinstance(value,dict):return {key:_rewrite_home_paths(item,old_home,new_home) for key,item in value.items()}
    return value


def _redact_migration_secrets(value):
    """Replace secret-like JSON values with a placeholder (keys are kept so import can merge)."""
    if isinstance(value,dict):
        return {key:(MIGRATION_REDACTED if _is_sensitive_key(key) and not isinstance(item,(dict,list)) and item not in (None,"")
                     else _redact_migration_secrets(item)) for key,item in value.items()}
    if isinstance(value,list):return [_redact_migration_secrets(item) for item in value]
    return value


def _merge_preserving_secrets(incoming, existing):
    """Merge restored JSON over destination JSON without writing placeholders over real secrets."""
    if isinstance(incoming,dict):
        existing=existing if isinstance(existing,dict) else {}
        merged={}
        for key,item in incoming.items():
            if item==MIGRATION_REDACTED:
                if key in existing and existing[key]!=MIGRATION_REDACTED:merged[key]=existing[key]
                continue
            merged[key]=_merge_preserving_secrets(item,existing.get(key))
        for key,item in existing.items():
            if key not in merged and key not in incoming and _is_sensitive_key(key):merged[key]=item
        return merged
    if isinstance(incoming,list):return [_merge_preserving_secrets(item,None) for item in incoming]
    return incoming


_TOML_ASSIGNMENT=re.compile(r"^(\s*)([A-Za-z0-9_.\"'-]+)(\s*=\s*)(.*)$")
_TOML_TABLE=re.compile(r"^\s*\[\[?([^\]]+)\]\]?\s*(#.*)?$")


def _redact_toml_secrets(text):
    """Line-based TOML redaction for keys whose names look secret (handles single-line values)."""
    lines=[]
    for line in text.splitlines():
        match=_TOML_ASSIGNMENT.match(line)
        if match and _is_sensitive_key(match.group(2).strip("\"'")):
            line=f'{match.group(1)}{match.group(2)}{match.group(3)}"{MIGRATION_REDACTED}"'
        lines.append(line)
    return "\n".join(lines)+("\n" if text.endswith("\n") else "")


def _merge_toml_secrets(incoming, existing):
    """Restore destination values for redacted TOML lines; drop redacted lines with no destination value."""
    known={};section=""
    for line in (existing or "").splitlines():
        table=_TOML_TABLE.match(line)
        if table:section=table.group(1).strip();continue
        match=_TOML_ASSIGNMENT.match(line)
        if match:known[(section,match.group(2))]=line
    result=[];section=""
    for line in incoming.splitlines():
        table=_TOML_TABLE.match(line)
        if table:section=table.group(1).strip()
        match=_TOML_ASSIGNMENT.match(line)
        if match and MIGRATION_REDACTED in match.group(4):
            original=known.get((section,match.group(2)))
            if original is not None and MIGRATION_REDACTED not in original:result.append(original)
            continue
        result.append(line)
    return "\n".join(result)+("\n" if incoming.endswith("\n") else "")


_URL_USERINFO=re.compile(r"\b((?:https?|ftp)://)[^/@\s]+@",re.IGNORECASE)
_URL_PASSWORD=re.compile(r"\b([a-z][a-z0-9+.-]*://)[^/@\s:]+:[^/@\s]+@",re.IGNORECASE)


def _scrub_git_config(text):
    """Remove credentials embedded in Git remote URLs and HTTP auth headers."""
    out=[]
    for line in text.splitlines():
        if re.match(r"\s*extraheader\s*=",line,re.IGNORECASE):continue
        line=_URL_PASSWORD.sub(r"\1",line)
        line=_URL_USERINFO.sub(r"\1",line)
        out.append(line)
    return "\n".join(out)+("\n" if text.endswith("\n") else "")


def _scrub_npmrc(text):
    return "".join(line for line in text.splitlines(keepends=True)
                   if not re.search(r"(_auth|_authtoken|_password|:always-auth)",line,re.IGNORECASE))


def _migration_file_excluded(path):
    path=Path(path)
    if any(part in MIGRATION_SKIP_DIRS for part in path.parts):return True
    name=path.name.lower()
    if name in MIGRATION_ENV_TEMPLATES:return False
    if name in MIGRATION_SKIP_NAMES or name.startswith(".env"):return True
    if path.suffix.lower() in MIGRATION_SKIP_SUFFIXES:return True
    if name.endswith((".pem",".key")):return True
    return False


def _default_workspace_config(workspace_root):
    return {"schema_version":2,"settings":{"workspace_root":str(workspace_root)},"workspaces":[],"git_profiles":[]}


def create_workstation_bundle(home,destination,include_workspaces=False,progress=None):
    """Export portable configuration. Workspace Root configuration is always included;
    project folders beneath it are included only when include_workspaces is true."""
    home=Path(home).expanduser().resolve();destination=Path(destination).expanduser()
    destination.parent.mkdir(parents=True,exist_ok=True);items=[];workspace_files=0;workspace_bytes=0
    config_path=home/MIGRATION_CONFIG
    workspace_root=home/"Projects"
    saved_config=None
    try:
        if config_path.is_file():
            saved_config=json.loads(config_path.read_text(encoding="utf-8"))
            configured=Path(saved_config.get("settings",{}).get("workspace_root",str(workspace_root))).expanduser()
            workspace_root=configured if configured.is_absolute() else home/configured
    except (OSError,UnicodeError,json.JSONDecodeError,TypeError,AttributeError):saved_config=None
    workspace_root=workspace_root.resolve()
    profile_files=sorted(str(p.relative_to(home)) for p in (home/MIGRATION_PROFILE_DIR).glob("*.gitconfig") if p.is_file() and not p.is_symlink()) if (home/MIGRATION_PROFILE_DIR).is_dir() else []
    with zipfile.ZipFile(destination,"w",compression=zipfile.ZIP_DEFLATED) as archive:
        for relative in MIGRATION_FILES+profile_files:
            source=home/relative
            if relative==MIGRATION_CONFIG and saved_config is None:
                # The Workspace Root setting must travel even if DevPilot never saved a config file.
                content=json.dumps(_default_workspace_config(workspace_root),indent=2).encode("utf-8")
                archive.writestr("home/"+relative,content)
                items.append({"path":relative,"status":"included","generated":True,"size":len(content)})
                continue
            if not source.is_file():
                items.append({"path":relative,"status":"missing"});continue
            if source.is_symlink():
                items.append({"path":relative,"status":"skipped_symlink"});continue
            try:
                content=source.read_bytes()
                if relative.endswith(".json"):
                    content=json.dumps(_redact_migration_secrets(json.loads(content.decode("utf-8"))),ensure_ascii=False,indent=2).encode("utf-8")
                elif relative.endswith(".toml"):
                    content=_redact_toml_secrets(content.decode("utf-8")).encode("utf-8")
                archive.writestr("home/"+relative,content)
                items.append({"path":relative,"status":"included","size":len(content)})
            except (OSError,UnicodeError,json.JSONDecodeError) as exc:
                items.append({"path":relative,"status":"skipped","reason":str(exc)})
        workspace_manifest=[]
        if include_workspaces and workspace_root.is_dir() and workspace_root!=home:
            for root in sorted(workspace_root.iterdir()):
                if not root.is_dir() or root.is_symlink() or root.name.startswith("."):continue
                root_count=0;root_bytes=0
                for current,dirs,files in os.walk(root,followlinks=False):
                    current_path=Path(current)
                    dirs[:]=[d for d in dirs if d not in MIGRATION_SKIP_DIRS and not (current_path/d).is_symlink()]
                    for filename in files:
                        source=current_path/filename
                        if source.is_symlink() or _migration_file_excluded(source.relative_to(root)):continue
                        try:
                            relative=source.relative_to(workspace_root);arcname="workspaces/"+relative.as_posix()
                            if filename=="config" and current_path.name==".git":
                                data=_scrub_git_config(source.read_text(encoding="utf-8",errors="surrogateescape")).encode("utf-8",errors="surrogateescape")
                                info=zipfile.ZipInfo.from_file(source,arcname);info.compress_type=zipfile.ZIP_DEFLATED
                                archive.writestr(info,data);size=len(data)
                            elif filename==".npmrc":
                                data=_scrub_npmrc(source.read_text(encoding="utf-8",errors="surrogateescape")).encode("utf-8",errors="surrogateescape")
                                info=zipfile.ZipInfo.from_file(source,arcname);info.compress_type=zipfile.ZIP_DEFLATED
                                archive.writestr(info,data);size=len(data)
                            else:
                                archive.write(source,arcname);size=source.stat().st_size
                            root_count+=1;root_bytes+=size
                            if progress and root_count%200==0:progress(f"{root.name}: {root_count} files")
                        except OSError:continue
                if root_count:
                    workspace_manifest.append({"directory":root.name,"files":root_count,"bytes":root_bytes})
                    workspace_files+=root_count;workspace_bytes+=root_bytes
                    if progress:progress(f"{root.name}: {root_count} files")
        note=("Workspace Root configuration is always included. "
              +("Project folders directly under the Workspace Root are included recursively with Git history; dependencies, caches, environment files and credentials are excluded, and credentials embedded in Git remote URLs are removed. "
                if include_workspaces else "Project folders were not included (opt-in). ")
              +"SSH config is included; referenced private keys must be transferred separately and securely. Secret-like configuration values are replaced with a placeholder and are kept from the destination on import.")
        manifest={"format":MIGRATION_FORMAT,"version":MIGRATION_VERSION,"created_at":datetime.now().astimezone().isoformat(),"source_home":str(home),"workspace_root":str(workspace_root),"include_workspaces":bool(include_workspaces),"items":items,"workspaces":workspace_manifest,"workspace_files":workspace_files,"workspace_bytes":workspace_bytes,"excluded":["SSH private keys","GitHub/agent tokens and credential stores","shell rc files (may contain exported secrets)",".env files and credential files","credentials embedded in Git remote URLs","node_modules/vendor/virtual environments/build caches","database data directories","installed OS packages and binaries"],"note":note}
        archive.writestr("manifest.json",json.dumps(manifest,indent=2).encode("utf-8"))
    try:os.chmod(destination,0o600)
    except OSError:pass
    return manifest

def inspect_workstation_bundle(bundle_path):
    with zipfile.ZipFile(bundle_path,"r") as archive:
        infos=archive.infolist();names=[info.filename for info in infos]
        if "manifest.json" not in names:raise ValueError("Not a DevPilot workstation backup.")
        manifest=json.loads(archive.read("manifest.json").decode("utf-8"))
        if manifest.get("format")!=MIGRATION_FORMAT or manifest.get("version")!=MIGRATION_VERSION:raise ValueError("Unsupported backup format/version.")
        if len(infos)>MIGRATION_MAX_ENTRIES:raise ValueError("Backup contains too many entries.")
        if sum(info.file_size for info in infos)>MIGRATION_MAX_BYTES:raise ValueError("Backup is too large to restore safely.")
        for info in infos:
            name=info.filename
            if name.startswith("/") or "\\" in name or ".." in Path(name).parts:raise ValueError("Unsafe path detected in backup.")
            if ((info.external_attr>>16)&0o170000)==0o120000:raise ValueError("Backup contains a symbolic link, which is not allowed.")
        return manifest,[name for name in names if (name.startswith("home/") or name.startswith("workspaces/")) and not name.endswith("/")]


def summarize_bundle_members(available):
    """Split bundle members into configuration paths and per-project file counts for previews."""
    config=[];projects={}
    for name in available:
        if name.startswith("home/"):config.append(name[len("home/"):])
        elif name.startswith("workspaces/"):
            parts=name.split("/")
            if len(parts)>2:projects[parts[1]]=projects.get(parts[1],0)+1
    return config,projects


def restore_workstation_bundle(bundle_path,home,backup_manager,progress=None):
    manifest,available=inspect_workstation_bundle(bundle_path);home=Path(home).expanduser().resolve()
    old_home=manifest.get("source_home","");new_home=str(home)
    home_targets=[home/Path(member).relative_to("home") for member in available if member.startswith("home/")]
    # Back up every configuration file that will be overwritten, not only the default targets.
    safety_backup=backup_manager.create(extra_files=[t for t in home_targets if t.is_file()])
    restored=[]
    workspace_root=home/"Projects"
    config_member="home/"+MIGRATION_CONFIG
    with zipfile.ZipFile(bundle_path,"r") as archive:
        if config_member in available:
            try:
                config=json.loads(archive.read(config_member).decode("utf-8"))
                configured=Path(_rewrite_home_paths(config.get("settings",{}).get("workspace_root",str(workspace_root)),old_home,new_home)).expanduser()
                workspace_root=configured if configured.is_absolute() else home/configured
            except (UnicodeError,json.JSONDecodeError,TypeError,AttributeError):pass
        workspace_root=workspace_root.resolve()
        for count,member in enumerate(available,1):
            if progress and count%200==0:progress(f"Restored {count} of {len(available)} files")
            if member.startswith("home/"):
                relative=Path(member).relative_to("home")
                target=(home/relative).resolve()
                if not target.is_relative_to(home):raise ValueError("Unsafe destination path.")
                text=archive.read(member).decode("utf-8")
                if relative.suffix.lower()==".json":
                    try:
                        data=_rewrite_home_paths(json.loads(text),old_home,new_home)
                        if target.is_file():
                            try:data=_merge_preserving_secrets(data,json.loads(target.read_text(encoding="utf-8")))
                            except (OSError,UnicodeError,json.JSONDecodeError):data=_merge_preserving_secrets(data,None)
                        else:data=_merge_preserving_secrets(data,None)
                        text=json.dumps(data,ensure_ascii=False,indent=2)
                    except json.JSONDecodeError:pass
                elif relative.suffix.lower()==".toml":
                    existing=target.read_text(encoding="utf-8") if target.is_file() else ""
                    text=_merge_toml_secrets(_replace_home_in_text(text,old_home,new_home),existing)
                else:
                    text=_replace_home_in_text(text,old_home,new_home)
                target.parent.mkdir(parents=True,exist_ok=True)
                atomic_write(target,text,0o600)
                restored.append(str(relative))
            elif member.startswith("workspaces/"):
                relative=Path(member).relative_to("workspaces")
                target=(workspace_root/relative).resolve()
                if not target.is_relative_to(workspace_root):raise ValueError("Unsafe workspace destination path.")
                if target.is_file():
                    saved=safety_backup/"migration-workspaces"/relative
                    saved.parent.mkdir(parents=True,exist_ok=True)
                    shutil.copy2(target,saved)
                target.parent.mkdir(parents=True,exist_ok=True)
                info=archive.getinfo(member)
                mode=(info.external_attr>>16)&0o777
                with archive.open(member) as source,target.open("wb") as output:
                    shutil.copyfileobj(source,output)
                try:os.chmod(target,mode or 0o644)
                except OSError:pass
                restored.append("workspace:"+str(relative))
    return safety_backup,restored

def installed_state(pkg):
    q=run(["dpkg-query","-W","-f=${Status}",pkg],8)
    if q.returncode or "install ok installed" not in q.stdout:return "Not installed"
    p=run(["apt-cache","policy",pkg],8).stdout
    vals={}
    for line in p.splitlines():
        if ":" in line:
            k,v=line.strip().split(":",1); vals[k]=v.strip()
    return "Update available" if vals.get("Installed") and vals.get("Candidate") not in (None,"(none)",vals.get("Installed")) else "Installed"

def database_package_version(pkg):
    result=run(["dpkg-query","-W","-f=${Version}",pkg],8)
    if result.returncode==0 and result.stdout.strip():return result.stdout.strip()
    policy=run(["apt-cache","policy",pkg],8).stdout
    for line in policy.splitlines():
        if line.strip().startswith("Candidate:"):
            candidate=line.split(":",1)[1].strip()
            return candidate if candidate!="(none)" else "—"
    return "—"

def database_service_state(service):
    if not shutil.which("systemctl"):
        return {"unit_available":False,"active":"systemd unavailable","enabled":"—"}
    loaded=run(["systemctl","show",service,"--property=LoadState","--value"],8)
    if loaded.returncode or loaded.stdout.strip()!="loaded":
        return {"unit_available":False,"active":"unit not found","enabled":"—"}
    active=run(["systemctl","is-active",service],8)
    enabled=run(["systemctl","is-enabled",service],8)
    return {
        "unit_available":True,
        "active":active.stdout.strip() or "unknown",
        "enabled":enabled.stdout.strip() or "unknown",
    }

def parse_unmanaged_database_processes(ps_output):
    """Identify server processes not represented by DevPilot's APT/systemd records."""
    known={
        "mysqld":("MySQL-compatible server",3306),
        "mariadbd":("MariaDB server",3306),
        "postgres":("PostgreSQL server",5432),
        "redis-server":("Redis server",6379),
    }
    ignored={"bash","sh","dash","zsh","fish","grep","tail","ps","sudo","pkexec"}
    found=[]
    for line in ps_output.splitlines():
        fields=line.strip().split(None,1)
        if len(fields)!=2 or not fields[0].isdigit():continue
        pid,args=fields
        try:tokens=shlex.split(args)
        except ValueError:continue
        if not tokens:continue
        first_name=Path(tokens[0]).name.lower()
        if first_name in ignored:continue
        binary=next((token for token in tokens if Path(token).name in known),None)
        if not binary:continue
        if binary!=tokens[0] and not first_name.startswith(("ld-linux","ld-")):continue
        name,default_port=known[Path(binary).name]
        def option_value(option):
            prefix=option+"="
            for index,token in enumerate(tokens):
                if token.startswith(prefix):return token[len(prefix):]
                if token==option and index+1<len(tokens):return tokens[index+1]
            return ""
        raw_port=option_value("--port")
        try:port=int(raw_port) if raw_port else default_port
        except ValueError:port=default_port
        found.append({
            "pid":pid,"name":name,"binary":binary,"port":port,
            "datadir":option_value("--datadir"),
            "socket":option_value("--socket"),
        })
    return found


def mysql_sql_literal(value):
    """Encode a printable value as a MySQL string literal."""
    value=str(value)
    if any(ord(ch)<32 or ord(ch)==127 for ch in value):
        raise ValueError("Control characters are not allowed.")
    # Doubling quotes is safe whether or not NO_BACKSLASH_ESCAPES is enabled.
    return "'" + value.replace("\\", "\\\\").replace("'", "''") + "'"


def build_mysql_user_sql(username, password, privilege_mode, database=""):
    """Build SQL for a new local TCP account; never alter an existing account."""
    if not re.fullmatch(r"[A-Za-z0-9_]{1,32}", username or ""):
        raise ValueError("Username must contain 1–32 letters, digits, or underscores.")
    if len(password) < 12 or len(password) > 128:
        raise ValueError("Password must be between 12 and 128 characters.")
    if privilege_mode == "admin":
        grant = "GRANT ALL PRIVILEGES ON *.* TO {account} WITH GRANT OPTION;\nGRANT CREATE USER ON *.* TO {account} WITH GRANT OPTION;"
    elif privilege_mode == "database":
        if not re.fullmatch(r"[A-Za-z0-9_]{1,64}", database or ""):
            raise ValueError("Database name must contain 1–64 letters, digits, or underscores.")
        grant = f"GRANT ALL PRIVILEGES ON `{database}`.* TO {{account}};"
    else:
        raise ValueError("Choose a supported privilege level.")
    account = mysql_sql_literal(username) + "@'127.0.0.1'"
    return (
        f"CREATE USER {account} IDENTIFIED BY {mysql_sql_literal(password)};\n"
        + grant.format(account=account)
        + "\nFLUSH PRIVILEGES;\n"
    )


_CONTROL_CHARS=re.compile(r"[\x00-\x1f\x7f]")


def _reject_control_chars(value,label):
    value=str(value)
    if _CONTROL_CHARS.search(value):raise ValueError(f"{label} must not contain line breaks or control characters.")
    return value


def git_config_quote(value,label="Value"):
    """Quote a git-config value so it cannot start a new line, section or comment."""
    value=_reject_control_chars(value,label)
    return '"'+value.replace("\\","\\\\").replace('"','\\"')+'"'


def render_git_identity_file(git_name,email):
    return f"[user]\n\tname = {git_config_quote(git_name,'Commit author name')}\n\temail = {git_config_quote(email,'Commit email')}\n"


def render_git_include_block(entries):
    """entries: iterable of (workspace_path, include_file). Returns the managed ~/.gitconfig block."""
    lines=[GIT_BEGIN]
    for workspace_path,include_file in entries:
        path=_reject_control_chars(str(workspace_path),"Workspace path")
        if not path.endswith("/"):path+="/"
        subsection=("gitdir:"+path+"**").replace("\\","\\\\").replace('"','\\"')
        lines.append(f'[includeIf "{subsection}"]\n\tpath = {git_config_quote(str(include_file),"Include path")}')
    lines.append(GIT_END)
    return "\n".join(lines)


_SSH_TOKEN=re.compile(r"[A-Za-z0-9._-]{1,253}")


def render_ssh_alias_block(profiles):
    """Render managed SSH Host aliases for SSH profiles, validating every interpolated value."""
    lines=[SSH_BEGIN]
    for profile in profiles:
        if profile.get("auth")!="ssh":continue
        alias=profile.get("host_alias","");host=profile.get("host","")
        if not _SSH_TOKEN.fullmatch(alias or ""):raise ValueError(f"Invalid SSH host alias for profile {profile.get('name','')!r}.")
        if not _SSH_TOKEN.fullmatch(host or ""):raise ValueError(f"Invalid Git host for profile {profile.get('name','')!r}.")
        key=_reject_control_chars(str(Path(profile.get("key_path","")).expanduser()),"SSH key path")
        if '"' in key:raise ValueError("SSH key path must not contain quotes.")
        key_value=f'"{key}"' if any(ch.isspace() for ch in key) else key
        lines+=[f"Host {alias}",f"    HostName {host}","    User git",f"    IdentityFile {key_value}","    IdentitiesOnly yes",""]
    lines.append(SSH_END)
    return "\n".join(lines)


def validate_git_profile(data):
    """Validate user-entered Git profile fields; returns a cleaned copy or raises ValueError."""
    cleaned={key:str(value).strip() for key,value in data.items()}
    for key,label in (("name","Profile label"),("git_name","Commit author name"),("email","Commit email"),("host","Git host"),("username","Hosting username")):
        if not cleaned.get(key):raise ValueError(f"{label} is required.")
        _reject_control_chars(cleaned[key],label)
    if not re.fullmatch(r"[^@\s]+@[^@\s]+\.[^@\s]+",cleaned["email"]):raise ValueError("Commit email must look like name@example.com.")
    if not _SSH_TOKEN.fullmatch(cleaned["host"]) or "." not in cleaned["host"]:raise ValueError("Git host must be a hostname such as github.com.")
    if not re.fullmatch(r"[A-Za-z0-9](?:[A-Za-z0-9._-]{0,98})",cleaned["username"]):raise ValueError("Hosting username contains unsupported characters.")
    cleaned["auth"]=cleaned.get("auth","ssh").lower()
    if cleaned["auth"] not in ("ssh","https"):raise ValueError("Authentication must be ssh or https.")
    return cleaned


def make_ssh_alias(host,label,existing_aliases=()):
    base=f"{host.split('.')[0]}-{''.join(c for c in label.lower() if c.isascii() and (c.isalnum() or c=='-'))}".strip("-") or "git-profile"
    alias=base;n=2
    while alias in existing_aliases:alias=f"{base}-{n}";n+=1
    return alias


def ssh_key_settings_url(host):
    """Resolve the SSH public-key settings page from a Git hosting domain."""
    value=(host or "").strip()
    if not value:
        raise ValueError("Git host is required.")
    parsed=urlparse(value if "://" in value else "//"+value)
    hostname=(parsed.hostname or "").lower().rstrip(".")
    if hostname=="github.com":
        return "https://github.com/settings/keys"
    if hostname=="gitlab.com":
        return "https://gitlab.com/-/profile/keys"
    if not hostname:
        raise ValueError("Git host must be a valid hostname.")
    # For self-hosted GitLab, the standard profile SSH-key route is used.
    return f"https://{hostname}/-/profile/keys"


def _validate_access_credentials(username,password):
    if not re.fullmatch(r"[A-Za-z0-9_]{1,32}",username or ""):
        raise ValueError("Username must contain 1–32 letters, digits, or underscores.")
    if not 12<=len(password)<=128:
        raise ValueError("Password must be between 12 and 128 characters.")


def _sql_string_literal(value):
    value=str(value)
    if any(ord(ch)<32 or ord(ch)==127 for ch in value):
        raise ValueError("Control characters are not allowed.")
    return "'" + value.replace("'","''") + "'"


def build_postgresql_user_sql(username,password,database):
    """Create a local PostgreSQL login scoped to one existing database."""
    _validate_access_credentials(username,password)
    if not re.fullmatch(r"[A-Za-z0-9_]{1,63}",database or ""):
        raise ValueError("Database name must contain 1–63 letters, digits, or underscores.")
    role='"'+username+'"'
    db='"'+database+'"'
    return (
        f"CREATE ROLE {role} WITH LOGIN PASSWORD {_sql_string_literal(password)};\n"
        f"GRANT CONNECT ON DATABASE {db} TO {role};\n"
        f"GRANT USAGE, CREATE ON SCHEMA public TO {role};\n"
        f"GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public TO {role};\n"
        f"GRANT ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public TO {role};\n"
    )


def build_redis_acl_command(username,password,key_pattern):
    """Build a RESP command for a non-admin Redis application ACL user."""
    _validate_access_credentials(username,password)
    if (not re.fullmatch(r"[A-Za-z0-9:_*.-]{1,128}",key_pattern or "")
            or key_pattern.startswith("*") or key_pattern=="*"):
        raise ValueError("Key pattern must start with a literal prefix and may contain letters, digits, colon, underscore, dot, hyphen, and *.")
    args=["ACL","SETUSER",username,"reset","on",">"+password,"~"+key_pattern,
          "+@read","+@write","+@connection","+@transaction"]
    chunks=[f"*{len(args)}\r\n"]
    for arg in args:
        chunks.append(f"${len(arg.encode('utf-8'))}\r\n")
        chunks.append(arg+"\r\n")
    return "".join(chunks)



def redis_pipe_error_count(transcript):
    """Return the error count reported by `redis-cli --pipe`, or None when absent."""
    match=re.search(r"errors:\s*(\d+)",transcript or "")
    return int(match.group(1)) if match else None


def redis_acl_user_exists(acl_list,username):
    """Return whether ACL LIST contains the exact Redis username."""
    return any(
        line.startswith("user "+username+" ")
        or line=="user "+username
        for line in acl_list.splitlines()
    )


def github_cli_auth_status(profile):
    """Return (label, detail) for the selected GitHub account without exposing credentials."""
    if not shutil.which("gh"):
        return "CLI missing", "GitHub CLI is not installed"
    host=(profile.get("host") or "github.com").strip()
    username=(profile.get("username") or "").strip()
    try:
        result=subprocess.run(
            ["gh","auth","status","--hostname",host],
            capture_output=True,text=True,timeout=10,check=False
        )
    except (OSError,subprocess.TimeoutExpired) as exc:
        return "Unknown", str(exc)
    output=(result.stdout or "")+"\n"+(result.stderr or "")
    # gh reports one or more accounts; identify this profile's exact account.
    account_pattern=rf"Logged in to {re.escape(host)} account {re.escape(username)}(?:\s|$)"
    match=re.search(account_pattern,output,re.IGNORECASE)
    if match:
        tail=output[match.end():].splitlines()
        active=any("Active account: true" in line for line in tail[:3])
        if active:
            return "Authenticated", f"GitHub account: {username} (active)"
        return "Authenticated (inactive)", f"GitHub account: {username} is saved but not active"
    if result.returncode==0:
        return "Not authenticated", f"No saved GitHub CLI login for {username} on {host}"
    return "Not authenticated", f"GitHub CLI has no usable login for {username} on {host}"


def install_desktop_shortcuts():
    """Install a self-contained launcher in a stable per-user location."""
    source_script=Path(__file__).resolve()
    data_home=Path(os.environ.get("XDG_DATA_HOME",HOME/".local/share")).expanduser()
    install_dir=data_home/"devpilot"
    install_dir.mkdir(parents=True,exist_ok=True)
    installed_script=install_dir/"linux_work_setup.py"
    # Copy atomically so launching from the installed copy can also update itself.
    if source_script != installed_script.resolve():
        temp_script=install_dir/".linux_work_setup.py.tmp"
        shutil.copy2(source_script,temp_script)
        os.replace(temp_script,installed_script)
    source_assets=source_script.parent/"assets"
    target_assets=install_dir/"assets"
    if source_assets.is_dir() and source_assets.resolve()!=target_assets.resolve():
        if target_assets.exists():
            shutil.rmtree(target_assets)
        shutil.copytree(source_assets,target_assets)

    icon_source=target_assets/"devpilot.svg"
    icon_dir=data_home/"icons"/"hicolor"/"scalable"/"apps"
    applications_dir=data_home/"applications"
    icon_dir.mkdir(parents=True,exist_ok=True)
    applications_dir.mkdir(parents=True,exist_ok=True)
    icon_target=icon_dir/"devpilot.svg"
    if icon_source.is_file():
        shutil.copy2(icon_source,icon_target)
    icon_value=str(icon_target) if icon_target.is_file() else "applications-development"

    escaped_script=str(installed_script).replace("\\","\\\\").replace('"','\\"')
    desktop_entry=(
        "[Desktop Entry]\n"
        "Version=1.0\n"
        "Type=Application\n"
        "Name=DevPilot\n"
        "Comment=Linux development environment manager\n"
        f'Exec=/usr/bin/python3 "{escaped_script}"\n'
        "TryExec=/usr/bin/python3\n"
        f"Icon={icon_value}\n"
        "Terminal=false\n"
        "Categories=Development;Utility;\n"
        "StartupNotify=true\n"
    )
    launcher=applications_dir/"devpilot.desktop"
    atomic_write(launcher,desktop_entry,0o755)

    desktop_dir=None
    if shutil.which("xdg-user-dir"):
        result=run(["xdg-user-dir","DESKTOP"],5)
        if result.returncode==0 and result.stdout.strip():
            candidate=Path(result.stdout.strip()).expanduser()
            if candidate.is_absolute():
                desktop_dir=candidate
    if desktop_dir is None:
        for candidate in (HOME/"Desktop",HOME/"سطح المكتب"):
            if candidate.exists():
                desktop_dir=candidate
                break
    if desktop_dir is None:
        desktop_dir=HOME/"Desktop"
    desktop_dir.mkdir(parents=True,exist_ok=True)
    desktop_launcher=desktop_dir/"DevPilot.desktop"
    atomic_write(desktop_launcher,desktop_entry,0o755)
    os.chmod(desktop_launcher,0o755)
    if shutil.which("gio"):
        try:
            subprocess.run(["gio","set",str(desktop_launcher),"metadata::trusted","true"],
                           capture_output=True,text=True,timeout=5,check=False)
        except (OSError,subprocess.TimeoutExpired):
            pass
    if shutil.which("update-desktop-database"):
        try:
            subprocess.run(["update-desktop-database",str(applications_dir)],
                           capture_output=True,text=True,timeout=5,check=False)
        except (OSError,subprocess.TimeoutExpired):
            pass
    return launcher,desktop_launcher

def update_opencode_serena_config(content, command=None, enabled=None):
    """Merge Serena into valid OpenCode JSON without dropping unrelated settings."""
    try:data=json.loads(content) if content.strip() else {}
    except json.JSONDecodeError as exc:raise ValueError("OpenCode config is not strict JSON; JSONC/comments are left untouched.") from exc
    if not isinstance(data,dict):raise ValueError("OpenCode config root must be a JSON object.")
    mcp=data.setdefault("mcp",{})
    if not isinstance(mcp,dict):raise ValueError("OpenCode 'mcp' setting must be a JSON object.")
    entry=mcp.get("serena",{})
    if not isinstance(entry,dict):raise ValueError("Existing OpenCode Serena entry is not an object.")
    entry=dict(entry);entry.setdefault("type","local")
    if command is not None:entry["command"]=list(command)
    if enabled is not None:entry["enabled"]=bool(enabled)
    mcp["serena"]=entry
    return json.dumps(data,indent=2,ensure_ascii=False)+"\n"


def summarize_ccusage_json(payload):
    """Extract ccusage JSON even when CLI warnings surround the payload."""
    if not isinstance(payload,str):raise ValueError('ccusage output must be text.')
    decoder=json.JSONDecoder()
    data=None
    parse_error=None
    for index,char in enumerate(payload):
        if char!='{':continue
        try:
            candidate,end=decoder.raw_decode(payload[index:])
        except json.JSONDecodeError as exc:
            parse_error=exc
            continue
        if isinstance(candidate,dict):
            data=candidate
            break
    if data is None:raise ValueError('ccusage did not return a JSON object.') from parse_error
    rows=[]
    for key in ('daily','weekly','monthly','session','blocks'):
        value=data.get(key)
        if isinstance(value,list):rows.extend(x for x in value if isinstance(x,dict))
        elif isinstance(value,dict):rows.append(value)
    totals=data.get('totals') if isinstance(data.get('totals'),dict) else None
    if totals is None:
        for row in rows:
            if isinstance(row.get('totals'),dict):totals=row['totals'];break
    if totals is None:
        totals={}
        for row in rows:
            for key in ('inputTokens','outputTokens','cacheCreationTokens','cacheReadTokens','totalTokens','totalCost','costUSD','cost'):
                if isinstance(row.get(key),(int,float)):totals[key]=totals.get(key,0)+row[key]
    token_keys=('inputTokens','outputTokens','cacheCreationTokens','cacheReadTokens','totalTokens')
    tokens={key:totals[key] for key in token_keys if isinstance(totals.get(key),(int,float))}
    cost={key:totals[key] for key in ('totalCost','costUSD','cost') if isinstance(totals.get(key),(int,float))}
    metadata=data.get('metadata') if isinstance(data.get('metadata'),dict) else {}
    unpriced=metadata.get('unpricedModels') or metadata.get('unknownModels') or data.get('unpricedModels') or (totals.get('unpricedModels') if isinstance(totals,dict) else None) or []
    return {'rows':len(rows),'tokens':tokens,'cost':cost,
            'pricing_note':'Cost fields returned by source; pricing coverage is not independently verified.' if cost else 'No cost field returned; cost is unavailable, not zero.',
            'unpriced_models':unpriced}


def claude_mem_data_dir(home=None, environ=None):
    home=Path(home or HOME).expanduser()
    environ=os.environ if environ is None else environ
    configured=environ.get("CLAUDE_MEM_DATA_DIR","").strip()
    return Path(configured).expanduser() if configured else home/".claude-mem"


def claude_mem_worker_port(data_dir):
    try:
        port=int((Path(data_dir)/".worker.port").read_text(encoding="utf-8").strip())
        return port if 1 <= port <= 65535 else None
    except (OSError,ValueError):
        return None


def claude_mem_opencode_state(home=None):
    home=Path(home or HOME).expanduser()
    config=home/".config"/"opencode"/"opencode.json"
    plugin=home/".config"/"opencode"/"plugins"/"claude-mem.js"
    if plugin.is_file():return "Plugin file detected",plugin
    if config.is_file():
        try:
            data=json.loads(config.read_text(encoding="utf-8"))
            entries=data.get("plugin",[]) if isinstance(data,dict) else []
            if isinstance(entries,list) and any("claude-mem" in str(x).lower() for x in entries):
                return "Plugin reference detected",config
        except (OSError,json.JSONDecodeError):
            return "Config present; format not verified",config
    return "Not configured",config


def claude_mem_claude_code_state(home=None):
    root=Path(home or HOME).expanduser()/".claude"/"plugins"
    if not root.is_dir():return "Not configured",root
    try:
        for candidate in root.rglob("claude-mem"):
            if candidate.is_dir():return "Plugin directory detected",candidate
        for candidate in root.rglob("hooks.json"):
            try:
                if "claude-mem" in candidate.read_text(encoding="utf-8").lower():
                    return "Hook reference detected",candidate
            except OSError:continue
    except OSError:pass
    return "Not detected",root


class App(tk.Tk):
    def __init__(self):
        super().__init__(); self.title("DevPilot — v"+APP_VERSION)
        self.geometry("1080x740"); self.minsize(900,620)
        try:
            install_desktop_shortcuts()
        except Exception as e:
            # Launcher creation is best-effort; never prevent the main application from opening.
            print(f"DevPilot desktop shortcut could not be created: {e}")
        self.cfg=Config(); self.backup=Backup(); self.pkgmap={}
        self.agent_rows={}; self.agent_busy=False
        self.db_rows={}; self.db_busy=False
        self._ui(); self.refresh_packages(); self.refresh_database_servers(); self.refresh_workspaces(); self.refresh_profiles(); self.refresh_agents(); self.refresh_toolkit()
    def _ui(self):
        style=ttk.Style(self)
        try:style.theme_use("clam")
        except tk.TclError:pass
        h=ttk.Frame(self,padding=14);h.pack(fill="x")
        ttk.Label(h,text="DevPilot",font=("Sans",17,"bold")).pack(anchor="w")
        ttk.Label(h,text="Development Setup • Database servers • Project Workspaces • Git identities • AI agents",foreground="#555").pack(anchor="w")
        ttk.Button(h,text="Create Desktop Shortcut",command=self.create_desktop_shortcut).pack(anchor="e")
        self.tabs=ttk.Notebook(self);self.tabs.pack(fill="both",expand=True,padx=12,pady=(0,12))
        self.dev=ttk.Frame(self.tabs,padding=10);self.db=ttk.Frame(self.tabs,padding=10);self.ws=ttk.Frame(self.tabs,padding=10)
        self.git=ttk.Frame(self.tabs,padding=10);self.agents=ttk.Frame(self.tabs,padding=10)
        self.back=ttk.Frame(self.tabs,padding=10);self.toolkit=ttk.Frame(self.tabs,padding=10)
        for frame,label in [(self.dev,"Development Setup"),(self.db,"Database Servers"),(self.ws,"Project Workspaces"),(self.git,"Git Accounts & SSH"),(self.agents,"AI Agents"),(self.toolkit,"Developer Toolkit"),(self.back,"Backup & Recovery")]:
            self.tabs.add(frame,text=label)
        self._dev_ui();self._db_ui();self._ws_ui();self._git_ui();self._agents_ui();self._toolkit_ui();self._backup_ui()
    def create_desktop_shortcut(self):
        try:
            menu_launcher,desktop_launcher=install_desktop_shortcuts()
            messagebox.showinfo(
                "DevPilot shortcut created",
                f"Application menu launcher:\n{menu_launcher}\n\nDesktop shortcut:\n{desktop_launcher}\n\n"
                "If your desktop asks for confirmation, right-click DevPilot.desktop and choose "
                "'Allow Launching' or 'Trust and Launch'."
            )
        except Exception as exc:
            messagebox.showerror("Could not create shortcut",str(exc))

    def _dev_ui(self):
        bar=ttk.Frame(self.dev);bar.pack(fill="x")
        ttk.Label(bar,text="Select package rows or groups. Status is checked against APT.").pack(side="left")
        ttk.Button(bar,text="Refresh",command=self.refresh_packages).pack(side="right")
        self.pkg=ttk.Treeview(self.dev,columns=("status",),show="tree headings",selectmode="extended")
        self.pkg.heading("#0",text="Package / Group");self.pkg.heading("status",text="Status")
        self.pkg.column("#0",width=650);self.pkg.column("status",width=180,anchor="center")
        self.pkg.pack(fill="both",expand=True,pady=8)
        row=ttk.Frame(self.dev);row.pack(fill="x")
        ttk.Button(row,text="Install missing selected",command=lambda:self.install("Not installed")).pack(side="left")
        ttk.Button(row,text="Update selected",command=lambda:self.install("Update available")).pack(side="left",padx=8)
        self.pbar=ttk.Progressbar(self.dev,mode="indeterminate");self.pbar.pack(fill="x",pady=8)
        self.plabel=ttk.Label(self.dev,text="Ready");self.plabel.pack(anchor="w")
        self.log=tk.Text(self.dev,height=6);self.log.pack(fill="x",pady=5)
    def _db_ui(self):
        ttk.Label(self.db,text="Database server installation and service management",font=("Sans",13,"bold")).pack(anchor="w")
        ttk.Label(
            self.db,
            text="Manage APT-installed MySQL, MariaDB, PostgreSQL, and Redis services. Manually launched servers are detected separately and are never stopped or modified here.",
            wraplength=960,foreground="#555"
        ).pack(anchor="w",pady=(3,8))
        top=ttk.Frame(self.db);top.pack(fill="x")
        ttk.Button(top,text="Refresh status",command=self.refresh_database_servers).pack(side="right")
        self.db_tree=ttk.Treeview(
            self.db,columns=("package","unit","status","version","details"),
            show="tree headings",height=8,selectmode="browse"
        )
        for col,title,width in [
            ("#0","Database server",165),("package","APT package",125),
            ("unit","Systemd unit",110),("status","Service state",115),
            ("version","Installed / candidate version",165),("details","Details",245)
        ]:
            self.db_tree.heading(col,text=title)
            self.db_tree.column(col,width=width,anchor="w")
        self.db_tree.pack(fill="both",expand=True,pady=8)
        actions=ttk.Frame(self.db);actions.pack(fill="x")
        self.db_install_btn=ttk.Button(actions,text="Install / Update selected",command=self.install_selected_database_server)
        self.db_install_btn.pack(side="left")
        self.db_start_btn=ttk.Button(actions,text="Start",command=lambda:self.database_service_action("start"))
        self.db_start_btn.pack(side="left",padx=(7,0))
        self.db_stop_btn=ttk.Button(actions,text="Stop",command=lambda:self.database_service_action("stop"))
        self.db_stop_btn.pack(side="left",padx=(7,0))
        self.db_restart_btn=ttk.Button(actions,text="Restart",command=lambda:self.database_service_action("restart"))
        self.db_restart_btn.pack(side="left",padx=(7,0))
        self.db_enable_btn=ttk.Button(actions,text="Enable at boot",command=lambda:self.database_service_action("enable"))
        self.db_enable_btn.pack(side="left",padx=(7,0))
        self.db_disable_btn=ttk.Button(actions,text="Disable at boot",command=lambda:self.database_service_action("disable"))
        self.db_disable_btn.pack(side="left",padx=(7,0))
        access_actions=ttk.Frame(self.db);access_actions.pack(fill="x",pady=(4,0))
        ttk.Label(access_actions,text="Access configuration:").pack(side="left",padx=(0,8))
        self.db_access_buttons={}
        for server_id,label in (
            ("mysql","Configure MySQL Access…"),
            ("mariadb","Configure MariaDB Access…"),
            ("postgresql","Configure PostgreSQL Access…"),
            ("redis","Configure Redis ACL…"),
        ):
            button=ttk.Button(
                access_actions,text=label,
                command=lambda sid=server_id:self.configure_database_access(sid)
            )
            button.pack(side="left",padx=(0,6))
            self.db_access_buttons[server_id]=button
        self.db_service_buttons=[self.db_start_btn,self.db_stop_btn,self.db_restart_btn,self.db_enable_btn,self.db_disable_btn]
        self.db_progress=ttk.Progressbar(self.db,mode="indeterminate")
        self.db_progress.pack(fill="x",pady=(8,3))
        self.db_status_label=ttk.Label(self.db,text="Ready",foreground="#555")
        self.db_status_label.pack(anchor="w")
        self.db_log=tk.Text(self.db,height=5,wrap="word")
        self.db_log.pack(fill="x",pady=(5,0))
        self.db_tree.bind("<<TreeviewSelect>>",self._db_selection_changed)
        self._db_selection_changed()


    def configure_mysql_access(self):
        """Backward-compatible entry point for the MySQL access button."""
        self.configure_database_access("mysql")

    def configure_database_access(self,server_id):
        labels={"mysql":"MySQL","mariadb":"MariaDB","postgresql":"PostgreSQL","redis":"Redis"}
        label=labels.get(server_id)
        if not label:return
        record=self.db_rows.get(server_id)
        if not record or not record.get("managed") or record.get("package_state")=="Not installed":
            messagebox.showinfo(f"{label} is not installed",f"Install the {label} Server first, then configure access.")
            return
        if record.get("active")!="active":
            messagebox.showinfo(f"{label} is not running",f"Start the {label} Server before configuring access.")
            return
        binaries={"mysql":("mysql",),"mariadb":("mariadb","mysql"),"postgresql":("psql",),"redis":("redis-cli",)}
        executable=next((shutil.which(name) for name in binaries[server_id] if shutil.which(name)),None)
        if not shutil.which("pkexec") or not executable:
            messagebox.showerror("Required tools missing",f"DevPilot needs pkexec and a client executable ({', '.join(binaries[server_id])}).")
            return

        dialog=tk.Toplevel(self)
        dialog.title(f"Configure {label} Access")
        dialog.transient(self);dialog.grab_set();dialog.resizable(False,False)
        body=ttk.Frame(dialog,padding=16);body.pack(fill="both",expand=True)
        ttk.Label(body,text=f"Create a local {label} application account",font=("Sans",12,"bold")).grid(
            row=0,column=0,columnspan=2,sticky="w",pady=(0,6)
        )
        descriptions={
            "mysql":"Uses local root socket authentication. Grants access only to the selected database.",
            "mariadb":"Uses local root socket authentication. Grants access only to the selected database.",
            "postgresql":"Uses the local postgres system account. Grants access only to the selected database and public schema.",
            "redis":"Uses local Redis ACL administration. Grants read/write application commands only for the selected key pattern.",
        }
        ttk.Label(body,text=descriptions[server_id],wraplength=490,foreground="#555").grid(
            row=1,column=0,columnspan=2,sticky="w",pady=(0,12)
        )
        ttk.Label(body,text="Username").grid(row=2,column=0,sticky="w",pady=4)
        username=tk.StringVar(value="devpilot_app")
        ttk.Entry(body,textvariable=username,width=34).grid(row=2,column=1,sticky="ew",pady=4)
        ttk.Label(body,text="Password (12–128 characters)").grid(row=3,column=0,sticky="w",pady=4)
        password=tk.StringVar()
        ttk.Entry(body,textvariable=password,show="•",width=34).grid(row=3,column=1,sticky="ew",pady=4)
        ttk.Label(body,text="Confirm password").grid(row=4,column=0,sticky="w",pady=4)
        confirm=tk.StringVar()
        ttk.Entry(body,textvariable=confirm,show="•",width=34).grid(row=4,column=1,sticky="ew",pady=4)
        scope=tk.StringVar(value="app_db" if server_id!="redis" else "app:*")
        if server_id=="redis":
            ttk.Label(body,text="Allowed key pattern").grid(row=5,column=0,sticky="w",pady=4)
            ttk.Entry(body,textvariable=scope,width=34).grid(row=5,column=1,sticky="ew",pady=4)
            scope_note="Redis ACLs are command/key based; they do not isolate logical Redis databases."
        else:
            ttk.Label(body,text="Existing database name").grid(row=5,column=0,sticky="w",pady=4)
            ttk.Entry(body,textvariable=scope,width=34).grid(row=5,column=1,sticky="ew",pady=4)
            scope_note="The database must already exist. DevPilot will not create, drop, or migrate databases."
        ttk.Label(body,text=scope_note,wraplength=490,foreground="#555").grid(
            row=6,column=0,columnspan=2,sticky="w",pady=(8,4)
        )
        body.columnconfigure(1,weight=1)
        buttons=ttk.Frame(body);buttons.grid(row=7,column=0,columnspan=2,sticky="e",pady=(14,0))
        ttk.Button(buttons,text="Cancel",command=dialog.destroy).pack(side="right",padx=(6,0))

        def submit():
            user=username.get().strip()
            secret=password.get()
            if secret!=confirm.get():
                messagebox.showerror("Password mismatch","The passwords do not match.",parent=dialog);return
            try:
                if server_id in ("mysql","mariadb"):
                    payload=build_mysql_user_sql(user,secret,"database",scope.get().strip())
                    access_scope=f"database '{scope.get().strip()}' only"
                elif server_id=="postgresql":
                    payload=build_postgresql_user_sql(user,secret,scope.get().strip())
                    access_scope=f"database '{scope.get().strip()}' and its public schema"
                else:
                    payload=build_redis_acl_command(user,secret,scope.get().strip())
                    access_scope=f"Redis keys matching '{scope.get().strip()}' and application read/write commands"
            except ValueError as exc:
                messagebox.showerror("Invalid account details",str(exc),parent=dialog);return
            if not messagebox.askyesno(
                f"Confirm {label} account",
                f"Create '{user}' with access to {access_scope}?\n\nExisting accounts are never overwritten. DevPilot will not save the password.",
                parent=dialog
            ):return
            dialog.destroy()
            for button in self.db_access_buttons.values():button.configure(state="disabled")
            self.db_status_label.config(text=f"Waiting for administrator authorization ({label})…")
            self.db_progress.start(12)
            def worker():
                try:
                    if server_id in ("mysql","mariadb"):
                        command=["pkexec",executable,"--protocol=socket","-u","root","--batch","--skip-column-names"]
                    elif server_id=="postgresql":
                        command=["pkexec","--user","postgres",executable,"--no-psqlrc","--set","ON_ERROR_STOP=1","--dbname",scope.get().strip()]
                    elif server_id=="redis":
                        check=subprocess.run(
                            ["pkexec",executable,"--raw","ACL","LIST"],
                            capture_output=True,text=True,timeout=30,check=False
                        )
                        if check.returncode:
                            code=check.returncode
                            detail=(check.stderr or check.stdout or "Redis ACL inspection failed.").strip()
                        elif redis_acl_user_exists(check.stdout,user):
                            code=1
                            detail=f"Redis user '{user}' already exists. Existing ACL users are never modified."
                        else:
                            command=["pkexec",executable,"--pipe"]
                            result=subprocess.run(command,input=payload,capture_output=True,text=True,timeout=60,check=False)
                            transcript=(result.stdout or "")+"\n"+(result.stderr or "")
                            summary=redis_pipe_error_count(transcript)
                            code=0 if result.returncode==0 and summary==0 else 1
                            detail=transcript.strip()
                    else:
                        result=subprocess.run(command,input=payload,capture_output=True,text=True,timeout=60,check=False)
                        code=result.returncode
                        detail=(result.stderr or result.stdout or "").strip()
                except (OSError,subprocess.TimeoutExpired) as exc:
                    code=1;detail=str(exc)
                self.after(0,self._database_access_done,server_id,label,user,code,detail)
            threading.Thread(target=worker,daemon=True).start()
        ttk.Button(buttons,text="Create account",command=submit).pack(side="right")
        dialog.bind("<Escape>",lambda _event:dialog.destroy())
        dialog.wait_window()

    def _database_access_done(self,server_id,label,username,code,detail):
        self.db_progress.stop()
        self._db_selection_changed()
        if code==0:
            self.db_status_label.config(text=f"{label} account '{username}' created successfully.")
            messagebox.showinfo(
                f"{label} access configured",
                f"Account '{username}' was created successfully.\n\n"
                "Use the server's local host and port in your database client.\n"
                "DevPilot did not save the password."
            )
        else:
            self.db_status_label.config(text=f"{label} account creation failed or was cancelled.")
            safe_detail=detail[-1800:] if detail else "Administrator authorization was cancelled or the server returned an error."
            if "already exists" in safe_detail.lower() or "duplicate" in safe_detail.lower():
                safe_detail+="\n\nThe existing account was left unchanged."
            messagebox.showerror(f"Could not configure {label} access",safe_detail)

    def _ws_ui(self):
        r=ttk.Frame(self.ws);r.pack(fill="x")
        ttk.Label(r,text="Workspace root").pack(side="left")
        self.rootvar=tk.StringVar(value=self.cfg.data["settings"]["workspace_root"])
        ttk.Entry(r,textvariable=self.rootvar).pack(side="left",fill="x",expand=True,padx=6)
        ttk.Button(r,text="Browse",command=self.browse_root).pack(side="left")
        ttk.Button(r,text="Save root",command=self.save_root).pack(side="left",padx=5)
        self.wst=ttk.Treeview(self.ws,columns=("path","profile"),show="tree headings")
        self.wst.heading("#0",text="Workspace");self.wst.heading("path",text="Directory");self.wst.heading("profile",text="Git profile")
        self.wst.column("#0",width=180);self.wst.column("path",width=550);self.wst.column("profile",width=180)
        self.wst.pack(fill="both",expand=True,pady=8)
        row=ttk.Frame(self.ws);row.pack(fill="x")
        ttk.Button(row,text="Create workspace",command=self.add_ws).pack(side="left")
        ttk.Button(row,text="Register existing folder",command=self.import_ws).pack(side="left",padx=6)
        ttk.Button(row,text="Assign Git profile…",command=self.assign_profile).pack(side="left")
        ttk.Button(row,text="Refresh",command=self.refresh_workspaces).pack(side="left",padx=6)
        ttk.Button(row,text="Apply assigned profiles",command=self.apply_workspace_profiles).pack(side="left",padx=6)
        ttk.Label(self.ws,text="A profile assigned to a workspace applies to repositories under that directory through Git conditional includes. Repository-local Git settings remain untouched.",wraplength=900,foreground="#555").pack(anchor="w",pady=10)
    def _git_ui(self):
        ttk.Label(self.git,text="Git profiles",font=("Sans",13,"bold")).pack(anchor="w")
        self.gitt=ttk.Treeview(self.git,columns=("name","email","auth","alias","status"),show="headings",height=9)
        for c,t,w in [("name","Profile / Git name",180),("email","Commit email",220),("auth","Method",85),("alias","SSH host alias",170),("status","GitHub status",220)]:
            self.gitt.heading(c,text=t);self.gitt.column(c,width=w)
        self.gitt.pack(fill="both",expand=True,pady=8)
        row=ttk.Frame(self.git);row.pack(fill="x")
        ttk.Button(row,text="Add Git account",command=self.add_profile).pack(side="left")
        ttk.Button(row,text="Edit selected",command=self.edit_profile).pack(side="left",padx=6)
        ttk.Button(row,text="Remove selected",command=self.remove_profile).pack(side="left")
        ttk.Button(row,text="Set up SSH…",command=self.setup_ssh).pack(side="left",padx=6)
        ttk.Button(row,text="Apply Git / SSH configuration",command=self.apply_git).pack(side="left")
        ttk.Button(row,text="Apply to project folder…",command=self.apply_git_to_folder).pack(side="left",padx=(6,0))
        ttk.Button(row,text="Set up HTTPS authentication",command=self.setup_https_authentication).pack(side="left",padx=(6,0))
        ttk.Button(row,text="Refresh auth status",command=self.refresh_profiles).pack(side="left",padx=(6,0))
        ttk.Label(self.git,text="SSH: each account gets a distinct key and Host alias. HTTPS: select an HTTPS profile and use Set up HTTPS authentication to sign in with GitHub CLI; DevPilot never asks for or stores your password or token.",wraplength=930,foreground="#555").pack(anchor="w",pady=10)
        self.gitstatus=ttk.Label(self.git,text="No changes applied yet.",foreground="#555");self.gitstatus.pack(anchor="w")
    def setup_https_authentication(self):
        selection=self.gitt.selection()
        if not selection:
            messagebox.showinfo("Select Git profile","Select the HTTPS Git profile you want to authenticate.")
            return
        profile=next((p for p in self.cfg.data["git_profiles"] if p["id"]==selection[0]),None)
        if not profile:
            messagebox.showerror("Profile not found","Refresh the Git profiles and try again.")
            return
        if profile.get("auth")!="https":
            messagebox.showinfo("SSH profile selected","This profile uses SSH. HTTPS authentication setup is only for HTTPS profiles.")
            return
        host=profile.get("host","github.com").strip()
        if not host or any(ch in host for ch in "/\\ \t\r\n"):
            messagebox.showerror("Invalid Git host","The profile's Git host is invalid.")
            return
        if not messagebox.askyesno("Set up HTTPS authentication",
            f"Configure secure HTTPS authentication for {host}?\n\n"
            "DevPilot will use GitHub CLI's browser/device login and configure Git to use its credential helper. "
            "Your GitHub password or token will not be entered into or stored by DevPilot."):
            return
        if not shutil.which("gh"):
            if not messagebox.askyesno("GitHub CLI required",
                "GitHub CLI (gh) is not installed. DevPilot will install it using APT. "
                "A progress window will remain visible while the system authorization prompt is handled."):
                return
            self._install_gh_async(profile)
            return
        self._launch_gh_login(profile)

    def _install_gh_async(self, profile):
        progress=tk.Toplevel(self)
        progress.title("Installing GitHub CLI")
        progress.transient(self)
        progress.resizable(False,False)
        ttk.Label(progress,text="Installing GitHub CLI (gh)…",font=("Sans",11,"bold")).pack(padx=18,pady=(16,6))
        ttk.Label(progress,text="Please approve the system authentication prompt if it appears.\nThis may take a few minutes.",justify="center").pack(padx=18,pady=4)
        bar=ttk.Progressbar(progress,mode="indeterminate",length=340)
        bar.pack(padx=18,pady=12)
        bar.start(12)
        status=tk.StringVar(value="Waiting for APT / administrator approval…")
        ttk.Label(progress,textvariable=status).pack(padx=18,pady=(0,14))
        progress.protocol("WM_DELETE_WINDOW",lambda:status.set("Installation continues in the background…"))
        def worker():
            try:
                result=subprocess.run(["pkexec","apt-get","install","-y","gh"],capture_output=True,text=True,check=False)
                code=result.returncode
                output=(result.stdout or "")+"\n"+(result.stderr or "")
            except OSError as exc:
                code=127;output=str(exc)
            self.after(0,lambda:self._finish_gh_install(progress,bar,status,profile,code,output))
        threading.Thread(target=worker,daemon=True).start()

    def _finish_gh_install(self, progress, bar, status, profile, code, output):
        try:
            bar.stop()
            progress.destroy()
        except tk.TclError:
            pass
        if code==0 and shutil.which("gh"):
            self.gitstatus.config(text="GitHub CLI installed successfully. Starting secure browser sign-in…")
            self._launch_gh_login(profile)
        else:
            detail=output.strip()[-2500:] or "APT installation failed or was cancelled."
            messagebox.showerror("GitHub CLI installation failed",detail)
            self.gitstatus.config(text="GitHub CLI installation failed. See the error details.")

    def _launch_gh_login(self, profile):
        host=profile.get("host","github.com").strip()
        if not profile.get("username","").strip():
            messagebox.showerror("Missing GitHub username","Edit this Git profile and enter its GitHub username first.")
            return
        quoted_host=shlex.quote(host)
        expected_login=shlex.quote(profile.get("username","").strip())
        if not profile.get("username","").strip():
            messagebox.showerror("Missing GitHub username","Edit this Git profile and enter its GitHub username first.")
            return
        command=(f"gh auth login --hostname {quoted_host} --git-protocol https --web && "
                 f"login=$(gh api user --hostname {quoted_host} --jq .login) && "
                 f"if [ \"$login\" != {expected_login} ]; then "
                 f"echo 'Signed-in GitHub account does not match this DevPilot profile.'; "
                 "echo \"Authenticated: $login\"; "
                 "exit 1; fi && "
                 f"gh auth setup-git --hostname {quoted_host}; rc=$?; "
                 "printf '\n\nHTTPS authentication setup finished (exit code %s).\n' \"$rc\"; "
                 "read -r -n 1 -s -p 'Press any key to close this terminal…'")
        terminal_specs=[
            ("x-terminal-emulator",lambda term:[term,"-e","bash","-lc",command]),
            ("gnome-terminal",lambda term:[term,"--","bash","-lc",command]),
            ("xfce4-terminal",lambda term:[term,"--command",f"bash -lc {shlex.quote(command)}"]),
            ("konsole",lambda term:[term,"-e","bash","-lc",command]),
            ("kitty",lambda term:[term,"bash","-lc",command]),
            ("alacritty",lambda term:[term,"-e","bash","-lc",command]),
        ]
        for name,builder in terminal_specs:
            terminal=shutil.which(name)
            if not terminal:continue
            try:
                process=subprocess.Popen(builder(terminal),cwd=str(HOME),start_new_session=True)
                self.gitstatus.config(text=f"GitHub CLI HTTPS sign-in started for {host}. Complete browser authorization; status will refresh when the terminal closes.")
                def refresh_after_login():
                    process.wait()
                    try:
                        self.after(0,self.refresh_profiles)
                    except tk.TclError:
                        pass
                threading.Thread(target=refresh_after_login,daemon=True).start()
                return
            except OSError as exc:
                self.gitstatus.config(text=f"Could not launch {name}: {exc}")
        messagebox.showerror("Terminal not found","No supported terminal emulator was found. Install a terminal emulator and try again.")

    def _toolkit_ui(self):
        ttk.Label(self.toolkit,text="DevPilot — Developer Productivity Toolkit",font=("Sans",16,"bold")).pack(anchor="w")
        ttk.Label(self.toolkit,text="RTK output optimization • Serena semantic engine • ccusage usage analytics • claude-mem persistent memory",foreground="#555").pack(anchor="w",pady=(2,10))
        self.tool_tabs=ttk.Notebook(self.toolkit);self.tool_tabs.pack(fill="both",expand=True)
        self.tool_overview=ttk.Frame(self.tool_tabs,padding=10);self.tool_integrations=ttk.Frame(self.tool_tabs,padding=10);self.tool_metrics=ttk.Frame(self.tool_tabs,padding=10)
        self.tool_tabs.add(self.tool_overview,text="Overview");self.tool_tabs.add(self.tool_integrations,text="Plugins / Integrations");self.tool_tabs.add(self.tool_metrics,text="Metrics")
        top=ttk.Frame(self.tool_overview);top.pack(fill="x");ttk.Button(top,text="Refresh status",command=self.refresh_toolkit).pack(side="right")
        self.tool_tree=ttk.Treeview(self.tool_overview,columns=("install","setup","version"),show="tree headings",height=6)
        for col,title,width in [("#0","Tool",140),("install","Installation",130),("setup","Integration / Health",340),("version","Version",150)]:
            self.tool_tree.heading(col,text=title);self.tool_tree.column(col,width=width,anchor="w")
        self.tool_tree.pack(fill="both",expand=True,pady=8);self.tool_tree.bind("<<TreeviewSelect>>",self._tool_selection_changed)
        self.tool_detail=tk.StringVar(value="Select RTK, Serena or ccusage to inspect its installation, configuration and actions.")
        ttk.Label(self.tool_overview,textvariable=self.tool_detail,wraplength=960,justify="left").pack(anchor="w",pady=5)
        actions=ttk.Frame(self.tool_overview);actions.pack(fill="x",pady=6)
        ttk.Button(actions,text="Install / Update",command=self.install_selected_tool).pack(side="left")
        ttk.Button(actions,text="Configure integration",command=self.configure_selected_tool).pack(side="left",padx=6)
        ttk.Button(actions,text="Diagnostics",command=self.tool_diagnostics).pack(side="left",padx=6)
        ttk.Button(actions,text="Open data / config",command=self.open_tool_config).pack(side="left",padx=6)
        ttk.Button(actions,text="Worker health",command=self.check_claude_mem_health).pack(side="left",padx=6)
        ttk.Button(actions,text="Disable telemetry",command=self.disable_claude_mem_telemetry).pack(side="left",padx=6)
        ttk.Label(self.tool_integrations,text="Configure RTK and Serena for supported clients. Existing JSON settings are backed up and merged; unsupported JSONC files are left untouched.",foreground="#555",wraplength=950).pack(anchor="w",pady=(0,8))
        clientrow=ttk.Frame(self.tool_integrations);clientrow.pack(fill="x",pady=4)
        ttk.Label(clientrow,text="Agent client:").pack(side="left")
        self.tool_client=tk.StringVar(value="OpenCode")
        ttk.Combobox(clientrow,textvariable=self.tool_client,state="readonly",values=("OpenCode","Claude Code","Codex"),width=18).pack(side="left",padx=8)
        ttk.Button(clientrow,text="Configure RTK for client",command=self.configure_rtk_client).pack(side="left",padx=4)
        ttk.Button(clientrow,text="Configure Serena for OpenCode",command=self.configure_serena_opencode).pack(side="left",padx=4)
        ttk.Button(clientrow,text="Enable / Disable Serena",command=self.toggle_serena_opencode).pack(side="left",padx=4)
        self.integration_tree=ttk.Treeview(self.tool_integrations,columns=("path","state","detail"),show="tree headings",height=11)
        for col,title,width in [("#0","Client / Integration",150),("path","Configuration path",400),("state","State",140),("detail","Detection detail",260)]:
            self.integration_tree.heading(col,text=title);self.integration_tree.column(col,width=width,anchor="w")
        self.integration_tree.pack(fill="both",expand=True,pady=8)
        ia=ttk.Frame(self.tool_integrations);ia.pack(fill="x")
        ttk.Button(ia,text="Open selected config",command=self.open_selected_integration_config).pack(side="left")
        ttk.Button(ia,text="Initialize Serena in selected workspace",command=self.initialize_serena).pack(side="left",padx=6)
        ttk.Button(ia,text="Install claude-mem for OpenCode",command=self.install_claude_mem_opencode).pack(side="left",padx=6)
        ttk.Button(ia,text="Install claude-mem for Claude Code",command=self.install_claude_mem_claude).pack(side="left",padx=6)
        ttk.Label(self.tool_metrics,text="Usage is collected directly from local CLIs. Missing cost fields are reported as unavailable; they are never treated as zero.",foreground="#555",wraplength=960).pack(anchor="w",pady=(0,8))
        mb=ttk.Frame(self.tool_metrics);mb.pack(fill="x")
        ttk.Button(mb,text="RTK savings report",command=lambda:self.run_tool_report("rtk")).pack(side="left")
        ttk.Button(mb,text="ccusage daily",command=lambda:self.run_tool_report("daily")).pack(side="left",padx=5)
        ttk.Button(mb,text="ccusage weekly",command=lambda:self.run_tool_report("weekly")).pack(side="left",padx=5)
        ttk.Button(mb,text="ccusage session",command=lambda:self.run_tool_report("session")).pack(side="left",padx=5)
        self.metric_tree=ttk.Treeview(self.tool_metrics,columns=("value","source"),show="tree headings",height=7)
        for col,title,width in [("#0","Metric",220),("value","Value",220),("source","Source / Coverage",380)]:
            self.metric_tree.heading(col,text=title);self.metric_tree.column(col,width=width,anchor="w")
        self.metric_tree.pack(fill="x",pady=8)
        self.metrics_output=tk.Text(self.tool_metrics,height=10,wrap="word");self.metrics_output.pack(fill="both",expand=True,pady=5)
        self.tool_status=tk.StringVar(value="Not refreshed yet.");ttk.Label(self.tool_overview,textvariable=self.tool_status,foreground="#555").pack(anchor="w")

    def _client_integration_rows(self):
        oc=HOME/".config"/"opencode"/"opencode.json";cs=HOME/".claude"/"settings.json";cm=HOME/".claude.json";cx=HOME/".codex"/"config.toml"
        def has(path,needle):
            try:return path.is_file() and needle.lower() in path.read_text(encoding="utf-8").lower()
            except OSError:return False
        parsed={}
        if oc.is_file():
            try:
                candidate=json.loads(oc.read_text(encoding="utf-8"))
                if isinstance(candidate,dict):parsed=candidate
            except (OSError,json.JSONDecodeError):pass
        mcp=parsed.get("mcp") if isinstance(parsed.get("mcp"),dict) else {}
        se=mcp.get("serena");plugin=HOME/".config"/"opencode"/"plugins"/"rtk.ts"
        return [
            ("OpenCode — RTK",plugin,"Configured" if plugin.is_file() else "Not configured","RTK plugin file" if plugin.is_file() else "Run rtk init --global --opencode"),
            ("OpenCode — Serena",oc,"Configured" if isinstance(se,dict) and se.get("enabled",True) else "Disabled / Missing","mcp.serena entry" if isinstance(se,dict) else "No Serena MCP entry"),
            ("Claude Code — RTK",cs,"Configured" if has(cs,"rtk hook claude") else "Not configured","RTK hook reference" if has(cs,"rtk hook claude") else "No RTK hook reference"),
            ("Claude Code — Serena",cm,"Configured" if has(cm,'"serena"') else "Not configured","Serena reference; runtime not verified" if has(cm,'"serena"') else "No Serena MCP reference"),
            ("Codex — RTK",HOME/".codex"/"hooks.json","Configured" if has(HOME/".codex"/"hooks.json","rtk") else "Not configured","RTK hook reference" if has(HOME/".codex"/"hooks.json","rtk") else "No RTK hook reference"),
            ("Codex — Serena",cx,"Configured" if has(cx,"mcp_servers.serena") else "Not configured","Serena MCP section" if has(cx,"mcp_servers.serena") else "No Serena MCP section"),
        ]

    def refresh_toolkit(self):
        if not hasattr(self,"tool_tree"):return
        definitions=[("rtk","RTK","rtk",HOME/".config"/"rtk"),("serena","Serena","serena",HOME/".serena"),("ccusage","ccusage","ccusage",HOME/".config"/"ccusage"),("claude-mem","claude-mem","claude-mem",claude_mem_data_dir())]
        self.tool_records={};self.tool_tree.delete(*self.tool_tree.get_children());linked={"rtk":[],"serena":[]};rows=self._client_integration_rows()
        for name,path,state,detail in rows:
            if "RTK" in name and state=="Configured":linked["rtk"].append(name.split(" — ")[0])
            if "Serena" in name and state=="Configured":linked["serena"].append(name.split(" — ")[0])
        for key,label,command,config in definitions:
            exe=shutil.which(command);install="Installed" if exe else "Not installed";version="—"
            if exe:
                try:
                    r=subprocess.run([exe,"--version"],capture_output=True,text=True,timeout=8,check=False);version=((r.stdout or r.stderr).strip().splitlines() or ["Unavailable"])[0][:110]
                except (OSError,subprocess.TimeoutExpired):version="Check failed"
            setup=("Configured in "+", ".join(sorted(set(linked[key]))) if linked.get(key) else "No client integration detected")
            if key=="ccusage":setup="CLI ready; reports queried on demand" if exe else "Use npx ccusage or install globally"
            if key=="claude-mem":
                oc_state,_=claude_mem_opencode_state();cc_state,_=claude_mem_claude_code_state();data_dir=claude_mem_data_dir();port=claude_mem_worker_port(data_dir)
                install="Installed" if exe else ("Data found" if data_dir.is_dir() else "Not installed")
                setup="OpenCode: "+oc_state+" | Claude Code: "+cc_state+" | Worker port: "+str(port or "unknown")
                version="Launcher detected" if exe else "Use npx claude-mem"
                config=data_dir
            self.tool_records[key]={"name":label,"exe":exe,"install":install,"version":version,"setup":setup,"config":config}
            self.tool_tree.insert("","end",iid=key,text=label,values=(install,setup,version))
        self.integration_tree.delete(*self.integration_tree.get_children())
        for name,path,state,detail in rows:self.integration_tree.insert("","end",text=name,values=(str(path),state,detail))
        self.tool_status.set("Detection refreshed. Config presence is distinct from live MCP connectivity.")
        self._tool_selection_changed()

    def _tool_selection_changed(self,event=None):
        sel=self.tool_tree.selection()
        if not sel:return
        r=self.tool_records.get(sel[0])
        if r:self.tool_detail.set(f"{r['name']} — {r['install']} | {r['version']}\nClient setup: {r['setup']}\nData/config path: {r['config']}\nLive MCP connectivity is not inferred from a config file.")

    def _selected_tool(self):
        sel=self.tool_tree.selection()
        if not sel:messagebox.showinfo("Select a tool","Select RTK, Serena or ccusage first.");return None
        return self.tool_records.get(sel[0])

    def _run_tool_async(self,command,timeout,callback,cwd=None):
        def worker():
            try:
                result=subprocess.run(command,cwd=cwd,capture_output=True,text=True,timeout=timeout,check=False);code=result.returncode;out=(result.stdout or "")+"\n"+(result.stderr or "")
            except (OSError,subprocess.TimeoutExpired) as exc:code=1;out=str(exc)
            try:self.after(0,lambda:callback(code,out))
            except tk.TclError:pass
        threading.Thread(target=worker,daemon=True).start()

    def install_selected_tool(self):
        r=self._selected_tool()
        if not r:return
        if r["name"]=="claude-mem":
            self.install_claude_mem_opencode()
            return
        commands={"RTK":(["sh","-c","curl -fsSL https://raw.githubusercontent.com/rtk-ai/rtk/refs/heads/master/install.sh | sh"],"curl"),
                  "Serena":(["uv","tool","install","-p","3.13","serena-agent"],"uv"),
                  "ccusage":(["npm","install","-g","ccusage"],"npm"),
                  "claude-mem":(["npx","--yes","claude-mem","install"],"npx")}
        cmd,manager=commands[r["name"]]
        if r["install"]=="Installed" and r["name"]!="claude-mem":cmd={"RTK":cmd,"Serena":["uv","tool","upgrade","serena-agent"],"ccusage":["npm","update","-g","ccusage"]}[r["name"]]
        if not shutil.which(manager):messagebox.showerror("Package manager missing",f"Required command not found: {manager}");return
        if not messagebox.askyesno("Install / Update "+r["name"],"Run this command?\n\n"+shlex.join(cmd)):return
        self._run_tool_async(cmd,300,lambda code,out:self._tool_install_done(r["name"],code,out))

    def _tool_install_done(self,name,code,out):
        self.metrics_output.delete("1.0","end");self.metrics_output.insert("1.0",out[-12000:]);self.tool_tabs.select(self.tool_metrics);self.refresh_toolkit()
        if code==0:messagebox.showinfo("Tool operation completed",f"{name} operation completed. Check the refreshed status.")
        else:messagebox.showerror("Tool operation failed",out[-2500:])

    def configure_selected_tool(self):
        r=self._selected_tool()
        if not r:return
        if r["name"]=="RTK":self.configure_rtk_client()
        elif r["name"]=="Serena":self.configure_serena_opencode()
        elif r["name"]=="claude-mem":self.install_claude_mem_opencode()
        else:messagebox.showinfo("ccusage","ccusage reads supported local coding-agent usage logs; it is not an MCP plugin. Use Metrics for usage reports.")

    def configure_rtk_client(self):
        exe=shutil.which("rtk")
        if not exe:messagebox.showerror("RTK not installed","Install RTK first.");return
        client=self.tool_client.get()
        commands={"Claude Code":[exe,"init","-g"],"OpenCode":[exe,"init","-g","--opencode"],"Codex":[exe,"init","-g","--codex"]}
        cmd=commands[client];targets=[HOME/".claude"/"settings.json",HOME/".claude"/"CLAUDE.md",HOME/".config"/"opencode"/"plugins"/"rtk.ts",HOME/".codex"/"hooks.json",HOME/".codex"/"AGENTS.md"]
        if not messagebox.askyesno("Configure RTK",f"Install RTK integration for {client}?\n\n{shlex.join(cmd)}\n\nRelated config files will be backed up."):return
        try:backup=self.backup.create(extra_files=targets)
        except OSError as exc:messagebox.showerror("Backup failed",str(exc));return
        self._run_tool_async(cmd,120,lambda code,out:self._rtk_setup_done(client,code,out,backup))

    def _rtk_setup_done(self,client,code,out,backup):
        try:
            exe=shutil.which("rtk");check=subprocess.run([exe,"init","--show"],capture_output=True,text=True,timeout=15,check=False) if exe else None
            verification=(check.stdout or check.stderr).strip() if check else "RTK executable unavailable."
        except (OSError,subprocess.TimeoutExpired) as exc:verification=str(exc)
        self.metrics_output.delete("1.0","end");self.metrics_output.insert("1.0",f"Client: {client}\nExit code: {code}\nBackup: {backup}\n\nRTK verification:\n{verification}\n\nOutput:\n{out[-7000:]}")
        self.tool_tabs.select(self.tool_metrics);self.refresh_toolkit()
        if code==0:messagebox.showinfo("RTK setup finished",f"RTK setup command completed for {client}. Restart that agent.")
        else:messagebox.showerror("RTK setup failed",out[-2000:])

    def configure_serena_opencode(self):
        exe=shutil.which("serena")
        if not exe:messagebox.showerror("Serena not installed","Install Serena first.");return
        path=HOME/".config"/"opencode"/"opencode.json"
        if not messagebox.askyesno("Configure Serena MCP","Add or update Serena as a local MCP server in OpenCode? Existing JSON settings will be backed up and preserved. Restart OpenCode after setup."):return
        try:
            old=path.read_text(encoding="utf-8") if path.exists() else ""
            updated=update_opencode_serena_config(old,[exe,"start-mcp-server","--project-from-cwd"],True)
            backup=self.backup.create(extra_files=[path]);atomic_write(path,updated,0o600)
            self.metrics_output.delete("1.0","end");self.metrics_output.insert("1.0",f"Updated: {path}\nBackup: {backup}\nRestart OpenCode to start the Serena MCP process.")
            self.tool_tabs.select(self.tool_metrics);self.refresh_toolkit()
            messagebox.showinfo("Serena config saved","OpenCode config updated. Live connectivity can be checked after OpenCode restarts.")
        except (OSError,ValueError) as exc:messagebox.showerror("Could not configure Serena",str(exc))

    def toggle_serena_opencode(self):
        path=HOME/".config"/"opencode"/"opencode.json"
        if not path.is_file():messagebox.showinfo("Serena not configured","Configure Serena for OpenCode first.");return
        try:
            data=json.loads(path.read_text(encoding="utf-8"));mcp=data.get("mcp") if isinstance(data,dict) else None;entry=mcp.get("serena") if isinstance(mcp,dict) else None
            if not isinstance(entry,dict):messagebox.showinfo("Serena not configured","No mcp.serena entry exists.");return
            enabled=not bool(entry.get("enabled",True))
            if not messagebox.askyesno("Change Serena state",f"Set Serena enabled = {str(enabled).lower()}?"):return
            backup=self.backup.create(extra_files=[path]);atomic_write(path,update_opencode_serena_config(json.dumps(data),enabled=enabled),0o600)
            self.metrics_output.delete("1.0","end");self.metrics_output.insert("1.0",f"Serena enabled: {enabled}\nBackup: {backup}\nRestart OpenCode for the change to take effect.")
            self.tool_tabs.select(self.tool_metrics);self.refresh_toolkit()
        except (OSError,ValueError) as exc:messagebox.showerror("Could not change Serena state",str(exc))

    def open_tool_config(self):
        r=self._selected_tool()
        if not r:return
        path=r["config"]
        if not path.exists():messagebox.showinfo("Not found",f"No config/data directory found at:\n{path}");return
        try:subprocess.Popen(["xdg-open",str(path)])
        except OSError as exc:messagebox.showerror("Could not open location",str(exc))

    def open_selected_integration_config(self):
        sel=self.integration_tree.selection()
        if not sel:messagebox.showinfo("Select integration","Select an integration row first.");return
        path=Path(self.integration_tree.item(sel[0],"values")[0]).expanduser();target=path if path.exists() else path.parent
        if not target.exists():messagebox.showinfo("Not found",f"Path does not exist:\n{path}");return
        try:subprocess.Popen(["xdg-open",str(target)])
        except OSError as exc:messagebox.showerror("Could not open location",str(exc))

    def tool_diagnostics(self):
        r=self._selected_tool()
        if not r:return
        lines=[f"{r['name']} diagnostics",f"Executable: {r['exe'] or 'not found'}",f"Install state: {r['install']}",f"Version: {r['version']}",f"Client setup: {r['setup']}",f"Config/data: {r['config']}"]
        self.metrics_output.delete("1.0","end");self.metrics_output.insert("1.0","\n".join(lines));self.tool_tabs.select(self.tool_metrics)

    def initialize_serena(self):
        sel=self.wst.selection()
        if not sel:messagebox.showinfo("Select workspace","Select a project in Project Workspaces first.");return
        workspace=next((w for w in self.cfg.data["workspaces"] if w["id"]==sel[0]),None)
        if not workspace:return
        if not messagebox.askyesno("Initialize Serena",f"Generate Serena project config in:\n{workspace['path']}?"):return
        exe=shutil.which("serena")
        if not exe:messagebox.showerror("Serena not installed","Install Serena first.");return
        self._run_tool_async([exe,"project","generate-yml"],120,lambda code,out:self._serena_setup_done(workspace,code,out),cwd=workspace["path"])

    def _serena_setup_done(self,workspace,code,out):
        path=Path(workspace["path"])/".serena"/"project.yml"
        self.metrics_output.delete("1.0","end");self.metrics_output.insert("1.0",f"Project: {workspace['path']}\nProject config found: {path.is_file()}\nExit code: {code}\n\n{out[-9000:]}")
        self.tool_tabs.select(self.tool_metrics);self.refresh_toolkit()
        if code==0:messagebox.showinfo("Serena setup","Serena project command completed. Check .serena/project.yml.")
        else:messagebox.showerror("Serena setup failed",out[-2000:])

    def run_tool_report(self,kind):
        if kind=="rtk":
            exe=shutil.which("rtk");cmd=[exe,"gain"] if exe else None
        else:
            exe=shutil.which("ccusage");sub={"daily":"daily","weekly":"weekly","session":"session"}.get(kind,"daily")
            if exe:cmd=[exe,sub,"--json"]
            elif shutil.which("npx"):exe=shutil.which("npx");cmd=[exe,"--yes","ccusage@latest",sub,"--json"]
            else:cmd=None
        if not cmd:messagebox.showinfo("CLI not found","Install the selected CLI or make it available on PATH.");return
        for item in self.metric_tree.get_children():self.metric_tree.delete(item)
        self.metrics_output.delete("1.0","end");self.metrics_output.insert("1.0",f"Running {shlex.join(cmd)}…")
        self._run_tool_async(cmd,120,lambda code,out:self._tool_report_done(kind,cmd,code,out))

    def _tool_report_done(self,kind,cmd,code,out):
        self.metrics_output.delete("1.0","end")
        if kind=="rtk":
            self.metric_tree.insert("","end",text="RTK gain report",values=("See report","Source: RTK CLI"))
            self.metrics_output.insert("1.0",f"Source: rtk gain\nExit code: {code}\nCollected: {datetime.now().isoformat(timespec='seconds')}\n\n{out.strip()}")
        elif code==0:
            try:
                summary=summarize_ccusage_json(out)
                self.metric_tree.insert("","end",text="Rows in report",values=(str(summary["rows"]),"ccusage JSON"))
                for key,value in summary["tokens"].items():self.metric_tree.insert("","end",text=key,values=(f"{value:,}","Reported by ccusage"))
                if summary["cost"]:
                    for key,value in summary["cost"].items():self.metric_tree.insert("","end",text=key,values=("$"+format(value,",.6f"),summary["pricing_note"]))
                else:self.metric_tree.insert("","end",text="Cost",values=("Unavailable",summary["pricing_note"]))
                if summary["unpriced_models"]:self.metric_tree.insert("","end",text="Unpriced models",values=(str(summary["unpriced_models"]),"ccusage metadata"))
                self.metrics_output.insert("1.0",f"Period: {kind}\nRows: {summary['rows']}\nPricing: {summary['pricing_note']}\nSource: {shlex.join(cmd)}\nCollected: {datetime.now().isoformat(timespec='seconds')}\n\nRaw JSON:\n{out[:16000]}")
            except ValueError as exc:self.metrics_output.insert("1.0",f"{exc}\n\nRaw output:\n{out[:16000]}")
        else:self.metrics_output.insert("1.0",f"Command failed (exit {code}): {shlex.join(cmd)}\n\n{out[-9000:]}")
        self.tool_tabs.select(self.tool_metrics)

    def _launch_claude_mem_installer(self,command,title):
        if not shutil.which("npx"):
            messagebox.showerror("Node.js / npx missing","Install Node.js 20.19+ (or 22.12+) and npm, then refresh.")
            return
        if not messagebox.askyesno(title,"This opens an interactive installer in a terminal. Review its agent and provider choices there. DevPilot will not choose a memory provider or enable cloud sync for you.\n\n"+shlex.join(command)):
            return
        shell_command=shlex.join(command)+"; rc=$?; printf '\\nInstaller exited with code %s.\\n' \"$rc\"; read -r -n 1 -s -p 'Press any key to close…'"
        terminal_specs=[
            ("x-terminal-emulator",lambda term:[term,"-e","bash","-lc",shell_command]),
            ("gnome-terminal",lambda term:[term,"--","bash","-lc",shell_command]),
            ("mate-terminal",lambda term:[term,"--","bash","-lc",shell_command]),
            ("xfce4-terminal",lambda term:[term,"--command","bash -lc "+shlex.quote(shell_command)]),
            ("konsole",lambda term:[term,"-e","bash","-lc",shell_command]),
            ("kitty",lambda term:[term,"bash","-lc",shell_command]),
            ("alacritty",lambda term:[term,"-e","bash","-lc",shell_command]),
        ]
        for name,builder in terminal_specs:
            terminal=shutil.which(name)
            if not terminal:continue
            try:
                process=subprocess.Popen(builder(terminal),cwd=str(HOME),start_new_session=True)
                self.tool_status.set(title+" started in "+name+". Complete setup, then refresh.")
                def refresh_after_install():
                    process.wait()
                    try:self.after(0,self.refresh_toolkit)
                    except tk.TclError:pass
                threading.Thread(target=refresh_after_install,daemon=True).start()
                return
            except OSError as exc:self.tool_status.set("Could not launch "+name+": "+str(exc))
        messagebox.showerror("Terminal not found","No supported terminal emulator found. Install x-terminal-emulator or another supported terminal.")

    def install_claude_mem_opencode(self):
        self._launch_claude_mem_installer(["npx","--yes","claude-mem","install","--ide","opencode"],"Install claude-mem for OpenCode")

    def install_claude_mem_claude(self):
        self._launch_claude_mem_installer(["npx","--yes","claude-mem","install"],"Install claude-mem")

    def check_claude_mem_health(self):
        data_dir=claude_mem_data_dir();port=claude_mem_worker_port(data_dir)
        if not port:
            messagebox.showinfo("Worker not detected","No valid .worker.port file found in "+str(data_dir)+". The worker may not have started.")
            return
        url="http://127.0.0.1:"+str(port)+"/api/health"
        def worker():
            try:
                import urllib.request
                with urllib.request.urlopen(url,timeout=3) as response:
                    status=response.status;body=response.read(4096).decode("utf-8","replace")
                result=(status,body,None)
            except Exception as exc:result=(None,"",str(exc))
            def finish():
                status,body,error=result
                if error:messagebox.showwarning("claude-mem worker unavailable","Local health request failed:\n"+error+"\n\nMemory data was not changed.")
                else:
                    self.metrics_output.delete("1.0","end")
                    self.metrics_output.insert("1.0","claude-mem worker health\nURL: "+url+"\nHTTP: "+str(status)+"\n\n"+body)
                    self.tool_tabs.select(self.tool_metrics)
            try:self.after(0,finish)
            except tk.TclError:pass
        threading.Thread(target=worker,daemon=True).start()
        self.tool_status.set("Checking local claude-mem worker…")

    def disable_claude_mem_telemetry(self):
        self._launch_claude_mem_installer(["npx","--yes","claude-mem","telemetry","disable"],"Disable claude-mem anonymous telemetry")

    def _backup_ui(self):
        ttk.Label(self.back,text="Local safety backups and portable workstation migration between Linux machines.",wraplength=950).pack(anchor="w")
        local=ttk.LabelFrame(self.back,text="Local backup",padding=8);local.pack(fill="x",pady=6)
        ttk.Button(local,text="Create backup now",command=self.do_backup).pack(side="left")
        migration=ttk.LabelFrame(self.back,text="Workstation Migration",padding=8);migration.pack(fill="x",pady=6)
        ttk.Label(migration,text="Export selected development configuration from this machine, then import it on another Linux workstation. This does not clone the OS or install packages.",wraplength=930).pack(anchor="w",pady=(0,6))
        self.include_workspace_projects=tk.BooleanVar(value=False)
        ttk.Label(migration,text="Workspace Root path and DevPilot workspace configuration are always included. This option controls only the actual project directories and their files.",wraplength=930).pack(anchor="w")
        ttk.Checkbutton(migration,text="Also include project folders inside the Workspace Root (with Git history)",variable=self.include_workspace_projects).pack(anchor="w",pady=(0,6))
        ttk.Button(migration,text="Export workstation backup…",command=self.export_workstation_backup).pack(side="left")
        ttk.Button(migration,text="Import to this machine…",command=self.import_workstation_backup).pack(side="left",padx=8)
        ttk.Label(migration,text="Private SSH keys and credential stores are deliberately excluded. SSH config is included; transfer private keys separately and securely.",wraplength=930,foreground="#8a5b00").pack(anchor="w",pady=(8,0))
        self.backlog=tk.Text(self.back,height=14);self.backlog.pack(fill="both",expand=True,pady=6)
    def _agents_ui(self):
        ttk.Label(self.agents,text="AI coding agents for your terminal",font=("Sans",13,"bold")).pack(anchor="w")
        ttk.Label(self.agents,text="Install, update, check, and launch official terminal agents. Installers run as your user; no sudo is used.",wraplength=960,foreground="#555").pack(anchor="w",pady=(3,8))
        self.agent_tree=ttk.Treeview(self.agents,columns=("status","version","command"),show="tree headings",height=7,selectmode="browse")
        ttk.Button(self.agents,text="Refresh status",command=self.refresh_agents).pack(anchor="e")
        for col,title,width in [("#0","Agent",220),("status","Status",150),("version","Version",220),("command","Terminal command",180)]:
            self.agent_tree.heading(col,text=title);self.agent_tree.column(col,width=width)
        self.agent_tree.pack(fill="both",expand=True,pady=8)
        details=ttk.LabelFrame(self.agents,text="Launch directory",padding=8);details.pack(fill="x",pady=(0,8))
        default_dir=Path(self.cfg.data["settings"].get("workspace_root",str(HOME/"Projects"))).expanduser()
        if not default_dir.is_dir():default_dir=HOME
        self.agent_workdir=tk.StringVar(value=str(default_dir))
        ttk.Entry(details,textvariable=self.agent_workdir).pack(side="left",fill="x",expand=True)
        ttk.Button(details,text="Browse…",command=self.browse_agent_workdir).pack(side="left",padx=(6,0))
        ttk.Button(details,text="Use selected workspace",command=self.use_selected_workspace).pack(side="left",padx=(6,0))
        actions=ttk.Frame(self.agents);actions.pack(fill="x")
        self.agent_install_btn=ttk.Button(actions,text="Install / Update selected",command=self.install_selected_agent);self.agent_install_btn.pack(side="left")
        self.agent_launch_btn=ttk.Button(actions,text="Launch in Terminal",command=self.launch_selected_agent);self.agent_launch_btn.pack(side="left",padx=8)
        self.agent_progress=ttk.Progressbar(self.agents,mode="indeterminate");self.agent_progress.pack(fill="x",pady=(8,3))
        self.agent_status_label=ttk.Label(self.agents,text="Ready",foreground="#555");self.agent_status_label.pack(anchor="w")
        self.agent_log=tk.Text(self.agents,height=7,wrap="word");self.agent_log.pack(fill="x",pady=(5,0))
        self.agent_tree.bind("<<TreeviewSelect>>",self._agent_selection_changed)
    def refresh_packages(self):
        self.pkg.delete(*self.pkg.get_children());self.pkgmap={}
        for group,pkgs in GROUPS.items():
            gid="g"+str(len(self.pkgmap));self.pkg.insert("","end",iid=gid,text=group,values=("",),open=True)
            for pkg in pkgs:
                state=installed_state(pkg);iid="p"+str(len(self.pkgmap));self.pkgmap[iid]=(pkg,state)
                self.pkg.insert(gid,"end",iid=iid,text=pkg,values=(state,))
        self.plabel.config(text="Package status refreshed.")
    def install(self,state):
        selected=[]
        for iid in self.pkg.selection():
            if iid in self.pkgmap:
                p,s=self.pkgmap[iid]
                if s==state:selected.append(p)
            else:
                for ch in self.pkg.get_children(iid):
                    if ch in self.pkgmap and self.pkgmap[ch][1]==state:selected.append(self.pkgmap[ch][0])
        selected=list(dict.fromkeys(selected))
        if not selected:messagebox.showinfo("No packages","No selected packages match this action.");return
        if not messagebox.askyesno("Confirm","Run APT for:\n"+", ".join(selected)):return
        self.pbar.start(12);self.plabel.config(text="APT is running…")
        threading.Thread(target=self._apt,args=(selected,),daemon=True).start()
    def _apt(self,pkgs):
        try:
            p=subprocess.Popen(["pkexec","apt-get","install","-y"]+pkgs,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True)
            for line in p.stdout:self.after(0,lambda x=line:self.log.insert("end",x))
            code=p.wait();self.after(0,self._apt_done,code)
        except Exception as e:self.after(0,self._apt_done,1,str(e))
    def _apt_done(self,code,err=None):
        self.pbar.stop();self.plabel.config(text="APT completed." if code==0 else f"APT failed ({code})")
        if err:self.log.insert("end",str(err))
        self.refresh_packages()
        self.refresh_database_servers()

    def refresh_database_servers(self):
        if not hasattr(self,"db_tree"):return
        self.db_tree.delete(*self.db_tree.get_children())
        self.db_rows={}
        managed_active_ports=set()
        for server in DATABASE_SERVERS:
            package_state=installed_state(server["package"])
            service=database_service_state(server["service"]) if package_state!="Not installed" else {
                "unit_available":False,"active":"not installed","enabled":"—"
            }
            if service["unit_available"] and service["active"]=="active":
                managed_active_ports.add(server["port"])
            version=database_package_version(server["package"])
            details=f"APT: {package_state} · Auto-start: {service['enabled']}"
            self.db_rows[server["id"]]={
                "managed":True,"server":server,"package_state":package_state,
                "unit_available":service["unit_available"],"active":service["active"],
                "enabled":service["enabled"],
            }
            self.db_tree.insert(
                "","end",iid=server["id"],text=server["name"],
                values=(server["package"],server["service"],service["active"],version,details)
            )
        ps=run(["ps","-eo","pid=,args="],8)
        if ps.returncode==0:
            for process in parse_unmanaged_database_processes(ps.stdout):
                if process["port"] in managed_active_ports:continue
                details=[f"PID {process['pid']}",f"Port {process['port']}"]
                if process["datadir"]:details.append(f"Data: {process['datadir']}")
                if process["socket"]:details.append(f"Socket: {process['socket']}")
                iid="external-"+process["pid"]
                self.db_rows[iid]={"managed":False,"process":process}
                self.db_tree.insert(
                    "","end",iid=iid,text=process["name"]+" (unmanaged)",
                    values=("External binary","No systemd unit","Running (manual)","—"," · ".join(details))
                )
        self.db_status_label.config(text="Database server status refreshed. Unmanaged processes are read-only here.")
        self._db_selection_changed()

    def _db_selection_changed(self,event=None):
        if not hasattr(self,"db_install_btn"):return
        selected=self.db_tree.selection()
        record=self.db_rows.get(selected[0]) if selected else None
        available=bool(record and record.get("managed") and not self.db_busy)
        can_manage=bool(
            available and record.get("package_state")!="Not installed"
            and record.get("unit_available")
        )
        self.db_install_btn.config(state="normal" if available else "disabled")
        for button in self.db_service_buttons:
            button.config(state="normal" if can_manage else "disabled")
        selected_id=selected[0] if selected else None
        for server_id,button in self.db_access_buttons.items():
            enabled=bool(
                selected_id==server_id and record and record.get("managed")
                and record.get("package_state")!="Not installed"
                and record.get("active")=="active" and not self.db_busy
            )
            button.config(state="normal" if enabled else "disabled")

    def _selected_database_server(self):
        selected=self.db_tree.selection()
        if not selected:
            messagebox.showinfo("Select a database server","Select a database server first.")
            return None
        record=self.db_rows.get(selected[0])
        if not record or not record.get("managed"):
            messagebox.showinfo(
                "Unmanaged database process",
                "This server was started outside APT/systemd. DevPilot will not stop, restart, or modify it. Manage it from the tool or script that launched it."
            )
            return None
        return record

    def _database_log(self,message):
        self.db_log.insert("end",message)
        self.db_log.see("end")

    def _start_database_task(self,command,label):
        if self.db_busy:return
        if not shutil.which("pkexec"):
            messagebox.showerror("Missing dependency","pkexec is required for privileged database server operations.")
            return
        self.db_busy=True
        self._db_selection_changed()
        self.db_progress.start(12)
        self.db_status_label.config(text=label+"…")
        self._database_log(f"\n$ {' '.join(shlex.quote(part) for part in command)}\n")
        threading.Thread(
            target=self._database_task_worker,args=(command,label),daemon=True
        ).start()

    def _database_task_worker(self,command,label):
        code=1;error=None
        try:
            process=subprocess.Popen(
                command,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,
                text=True,bufsize=1
            )
            if process.stdout:
                for line in process.stdout:self.after(0,self._database_log,line)
            code=process.wait()
        except Exception as exc:error=str(exc)
        self.after(0,self._database_task_done,label,code,error)

    def _database_task_done(self,label,code,error=None):
        self.db_progress.stop()
        self.db_busy=False
        if error:self._database_log(f"\nError: {error}\n")
        self._database_log(f"\n{label} finished with exit code {code}.\n")
        self.refresh_packages()
        self.refresh_database_servers()
        self.db_status_label.config(
            text=f"{label} completed." if code==0 else f"{label} failed (exit code {code}). Check the log."
        )
        self._db_selection_changed()

    def _external_processes_on_port(self,port):
        return [
            row["process"] for row in self.db_rows.values()
            if not row.get("managed") and row.get("process",{}).get("port")==port
        ]

    def install_selected_database_server(self):
        record=self._selected_database_server()
        if not record or self.db_busy:return
        server=record["server"]
        for conflict_id in server.get("conflicts",[]):
            conflict=self.db_rows.get(conflict_id)
            if conflict and conflict.get("package_state")!="Not installed":
                messagebox.showerror(
                    "Conflicting database servers",
                    f"{server['name']} and {conflict['server']['name']} cannot be installed together using their default APT configuration. Remove the other server only after backing up its databases."
                )
                return
        external=self._external_processes_on_port(server["port"])
        if external:
            process=external[0]
            messagebox.showwarning(
                "Database port already in use",
                f"An unmanaged database process is already using port {server['port']} (PID {process['pid']}).\n\n"
                f"Data directory: {process['datadir'] or 'not reported'}\n\n"
                "DevPilot will not install another server on that port. Inspect and safely stop or migrate the existing instance first."
            )
            return
        action="Install" if record["package_state"]=="Not installed" else "Update"
        if action=="Install":
            command=["pkexec","apt-get","install","-y",server["package"]]
        else:
            command=["pkexec","apt-get","install","--only-upgrade","-y",server["package"]]
        prompt=(
            f"{action} {server['name']} using APT package {server['package']}?\n\n"
            f"APT will use the candidate version from your configured repositories.\n"
            "The package may create a system data directory and start/enable its systemd service. "
            "DevPilot will not import or overwrite an unmanaged data directory.\n\nContinue?"
        )
        if not messagebox.askyesno(f"Confirm database server {action.lower()}",prompt):return
        self._start_database_task(command,f"{action} {server['name']}")

    def database_service_action(self,action):
        record=self._selected_database_server()
        if not record or self.db_busy:return
        if record["package_state"]=="Not installed" or not record["unit_available"]:
            messagebox.showinfo("Service unavailable","Install the APT server package and ensure its systemd unit exists first.")
            return
        server=record["server"]
        if action in ("start","restart"):
            external=self._external_processes_on_port(server["port"])
            if external:
                process=external[0]
                messagebox.showwarning(
                    "Database port already in use",
                    f"An unmanaged process is using port {server['port']} (PID {process['pid']}). Stop or reconfigure it before starting this systemd service."
                )
                return
        titles={"start":"Start","stop":"Stop","restart":"Restart","enable":"Enable at boot","disable":"Disable at boot"}
        if action not in titles:return
        command=["pkexec","systemctl",action,server["service"]]
        if not messagebox.askyesno(
            "Confirm database service action",
            f"{titles[action]} {server['name']}?\n\nCommand: systemctl {action} {server['service']}\n\n"
            "This action applies only to the APT/systemd-managed service, not manually launched processes."
        ):return
        self._start_database_task(command,f"{titles[action]} {server['name']}")

    def _agent_env(self):
        env=os.environ.copy()
        extra=[str(HOME/".local"/"bin"),str(HOME/".opencode"/"bin"),str(HOME/".claude"/"bin")]
        env["PATH"]=os.pathsep.join(extra+[env.get("PATH","")])
        return env
    def refresh_agents(self):
        if not hasattr(self,"agent_tree"):return
        self.agent_tree.delete(*self.agent_tree.get_children());self.agent_rows={}
        env=self._agent_env()
        for agent in AI_AGENTS:
            executable=shutil.which(agent["command"],path=env["PATH"])
            status="Not installed";version="—"
            if executable:
                status="Installed";version="Version unavailable"
                try:
                    result=subprocess.run([executable,"--version"],capture_output=True,text=True,timeout=8,check=False,env=env)
                    output=(result.stdout or result.stderr).strip().splitlines()
                    if result.returncode==0 and output:version=output[0][:100]
                except (OSError,subprocess.TimeoutExpired):pass
            self.agent_rows[agent["id"]]={"agent":agent,"executable":executable,"status":status,"version":version}
            self.agent_tree.insert("","end",iid=agent["id"],text=agent["name"],values=(status,version,agent["command"]))
        self.agent_status_label.config(text="Agent status refreshed. Select an agent to install, update, or launch.")
        self._agent_selection_changed()
    def _selected_agent(self):
        selected=self.agent_tree.selection()
        if not selected:
            messagebox.showinfo("Select an agent","Select an AI agent first.");return None
        return self.agent_rows.get(selected[0])
    def _agent_selection_changed(self,event=None):
        if not hasattr(self,"agent_launch_btn"):return
        selected=self.agent_tree.selection();record=self.agent_rows.get(selected[0]) if selected else None
        can_launch=bool(record and record.get("executable") and not self.agent_busy)
        self.agent_launch_btn.config(state="normal" if can_launch else "disabled")
        self.agent_install_btn.config(state="disabled" if self.agent_busy else "normal")
    def browse_agent_workdir(self):
        current=self.agent_workdir.get().strip() or str(HOME)
        path=filedialog.askdirectory(title="Choose a project directory",initialdir=current)
        if path:self.agent_workdir.set(path)
    def use_selected_workspace(self):
        selected=self.wst.selection()
        if not selected:
            messagebox.showinfo("Select workspace","Open Project Workspaces and select a workspace first.");return
        workspace=next((w for w in self.cfg.data["workspaces"] if w["id"]==selected[0]),None)
        if workspace:self.agent_workdir.set(workspace["path"])
    def install_selected_agent(self):
        record=self._selected_agent()
        if not record:return
        if not shutil.which("curl"):
            messagebox.showerror("Missing dependency","curl is required. Install it from the Development Setup tab, then refresh.");return
        agent=record["agent"];action="Install" if not record["executable"] else "Update / reinstall"
        prompt=(f"{action} {agent['name']} using its official installer?\n\n"
                f"Installer source: {agent['docs']}\n\nCommand:\n{agent['install_command']}\n\n"
                "The installer runs as your current Linux user (no sudo) and executes the vendor's installer script. Continue?")
        if not messagebox.askyesno("Confirm AI agent installation",prompt):return
        self.agent_busy=True;self._agent_selection_changed()
        self.agent_progress.start(12);self.agent_status_label.config(text=f"Installing / updating {agent['name']}…")
        self._append_agent_log(f"\n=== {action}: {agent['name']} ===\nSource: {agent['docs']}\n$ {agent['install_command']}\n")
        threading.Thread(target=self._agent_install_worker,args=(agent,),daemon=True).start()
    def _append_agent_log(self,text):
        self.agent_log.insert("end",text);self.agent_log.see("end")
    def _agent_install_worker(self,agent):
        code=1;error=None
        try:
            process=subprocess.Popen(["bash","-lc",agent["install_command"]],cwd=str(HOME),env=self._agent_env(),stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True,bufsize=1)
            if process.stdout:
                for line in process.stdout:self.after(0,self._append_agent_log,line)
            code=process.wait()
        except Exception as exc:error=str(exc)
        self.after(0,self._agent_install_done,agent["id"],code,error)
    def _agent_install_done(self,agent_id,code,error=None):
        self.agent_progress.stop();self.agent_busy=False
        if error:self._append_agent_log(f"\nInstaller error: {error}\n")
        self._append_agent_log(f"\nInstaller finished with exit code {code}.\n")
        self.refresh_agents()
        if code==0 and not self.agent_rows.get(agent_id,{}).get("executable"):
            self.agent_status_label.config(text="Installer finished, but command is not on DevPilot's PATH. Restart DevPilot or reopen your session, then Refresh.")
        elif code!=0:self.agent_status_label.config(text=f"Installer failed (exit code {code}). Check the log above.")
        self._agent_selection_changed()
    def launch_selected_agent(self):
        record=self._selected_agent()
        if not record:return
        executable=record.get("executable")
        if not executable:
            messagebox.showinfo("Agent not installed","Install this agent first, then refresh.");return
        directory=Path(self.agent_workdir.get().strip()).expanduser()
        if not directory.is_dir():
            messagebox.showerror("Invalid project directory","Choose an existing project directory before launching the agent.");return
        agent=record["agent"]
        command=(f"cd -- {shlex.quote(str(directory.resolve()))} && {shlex.quote(executable)}; rc=$?; "
                 "printf '\n\nAgent exited with code %s.\n' \"$rc\"; "
                 "read -r -n 1 -s -p 'Press any key to close this terminal…'")
        terminal_specs=[
            ("x-terminal-emulator",lambda term:[term,"-e","bash","-lc",command]),
            ("gnome-terminal",lambda term:[term,"--","bash","-lc",command]),
            ("xfce4-terminal",lambda term:[term,"--command",f"bash -lc {shlex.quote(command)}"]),
            ("konsole",lambda term:[term,"-e","bash","-lc",command]),
            ("kitty",lambda term:[term,"bash","-lc",command]),
            ("alacritty",lambda term:[term,"-e","bash","-lc",command]),
        ]
        env=self._agent_env()
        for name,builder in terminal_specs:
            terminal=shutil.which(name,path=env["PATH"])
            if not terminal:continue
            try:
                subprocess.Popen(builder(terminal),cwd=str(directory),env=env,start_new_session=True)
                self.agent_status_label.config(text=f"Launched {agent['name']} in {directory}");return
            except OSError as exc:self._append_agent_log(f"Could not launch {name}: {exc}\n")
        messagebox.showerror("Terminal not found","No supported terminal emulator was found. Install x-terminal-emulator or GNOME Terminal, then try again.")
    def browse_root(self):
        p=filedialog.askdirectory(initialdir=self.rootvar.get())
        if p:self.rootvar.set(p)
    def save_root(self):
        p=Path(self.rootvar.get()).expanduser()
        if not p.is_absolute():messagebox.showerror("Invalid path","Use an absolute path.");return
        self.cfg.data["settings"]["workspace_root"]=str(p);self.cfg.save()
        messagebox.showinfo("Saved","Workspace root saved.")
    def ask(self,title,fields):
        win=tk.Toplevel(self);win.title(title);win.transient(self);win.grab_set()
        vars={}
        for i,(key,label,default) in enumerate(fields):
            ttk.Label(win,text=label).grid(row=i,column=0,sticky="w",padx=10,pady=6)
            v=tk.StringVar(value=default);vars[key]=v
            ttk.Entry(win,textvariable=v,width=42).grid(row=i,column=1,padx=10,pady=6)
        out={"v":None}
        def ok():out["v"]={k:v.get().strip() for k,v in vars.items()};win.destroy()
        ttk.Button(win,text="Save",command=ok).grid(row=len(fields),column=1,sticky="e",padx=10,pady=10)
        win.wait_window();return out["v"]
    def add_ws(self):
        d=self.ask("Create workspace",[("name","Workspace name","")])
        if not d or not d["name"]:return
        path=Path(self.rootvar.get()).expanduser()/d["name"]
        if path.exists():messagebox.showerror("Exists","Folder already exists. Register it instead.");return
        try:path.mkdir(parents=True)
        except Exception as e:messagebox.showerror("Error",str(e));return
        self._save_ws(d["name"],path)
    def import_ws(self):
        p=filedialog.askdirectory(title="Choose existing workspace")
        if not p:return
        path=Path(p).resolve();d=self.ask("Register folder",[("name","Workspace name",path.name)])
        if d and d["name"]:self._save_ws(d["name"],path)
    def _save_ws(self,name,path):
        self.cfg.data["workspaces"].append({"id":str(uuid.uuid4()),"name":name,"path":str(path),"git_profile_id":None})
        self.cfg.save();self.refresh_workspaces()
    def refresh_workspaces(self):
        if not hasattr(self,"wst"):return
        self.wst.delete(*self.wst.get_children())
        for w in self.cfg.data["workspaces"]:
            pr=next((p["name"] for p in self.cfg.data["git_profiles"] if p["id"]==w.get("git_profile_id")),"Not assigned")
            self.wst.insert("","end",iid=w["id"],text=w["name"],values=(w["path"],pr))
    def refresh_profiles(self):
        if not hasattr(self,"gitt"):return
        self.gitt.delete(*self.gitt.get_children())
        for p in self.cfg.data["git_profiles"]:
            if p.get("auth")=="https":
                status,detail=github_cli_auth_status(p)
            else:
                key=Path(p.get("key_path","")).expanduser()
                status="SSH key ready" if key.is_file() else "SSH key missing"
                detail=str(key)
            self.gitt.insert("","end",iid=p["id"],values=(p["name"],p["email"],p["auth"],p.get("host_alias",""),status))
    def add_profile(self):
        d=self.ask("Add Git account",[("name","Profile label (e.g. Work)",""),("git_name","Commit author name",""),("email","Commit email",""),("host","Git host (github.com / gitlab.com)","github.com"),("username","Hosting username",""),("auth","Authentication: ssh or https","ssh")])
        if not d:return
        try:d=validate_git_profile(d)
        except ValueError as exc:messagebox.showerror("Invalid Git account",str(exc));return
        pid=str(uuid.uuid4())
        alias=make_ssh_alias(d["host"],d["name"],{p.get("host_alias") for p in self.cfg.data["git_profiles"]}) if d["auth"]=="ssh" else ""
        self.cfg.data["git_profiles"].append({"id":pid,"name":d["name"],"git_name":d["git_name"],"email":d["email"],"host":d["host"],"username":d["username"],"auth":d["auth"],"host_alias":alias,"key_path":str(HOME/".ssh"/f"id_ed25519_{alias}") if alias else ""})
        self.cfg.save();self.refresh_profiles()
    def selected_profile(self):
        sel=self.gitt.selection()
        if not sel:messagebox.showinfo("Select profile","Select a Git account first.");return None
        return next((p for p in self.cfg.data["git_profiles"] if p["id"]==sel[0]),None)
    def edit_profile(self):
        p=self.selected_profile()
        if not p:return
        d=self.ask("Edit Git account",[("name","Profile label",p["name"]),("git_name","Commit author name",p["git_name"]),("email","Commit email",p["email"]),("host","Git host",p["host"]),("username","Hosting username",p["username"]),("auth","Authentication (ssh or https)",p["auth"])])
        if not d:return
        try:d=validate_git_profile(d)
        except ValueError as exc:messagebox.showerror("Invalid Git account",str(exc));return
        p.update(name=d["name"],git_name=d["git_name"],email=d["email"],host=d["host"],username=d["username"],auth=d["auth"])
        if p["auth"]=="ssh":
            # Keep the existing alias and key so renaming a profile never orphans its SSH key.
            if not p.get("host_alias") or not p.get("key_path"):
                alias=make_ssh_alias(p["host"],p["name"],{x.get("host_alias") for x in self.cfg.data["git_profiles"] if x is not p})
                p["host_alias"]=alias;p["key_path"]=str(HOME/".ssh"/f"id_ed25519_{alias}")
        self.cfg.save();self.refresh_profiles();self.refresh_workspaces()
    def remove_profile(self):
        p=self.selected_profile()
        if not p:return
        if not messagebox.askyesno("Remove profile",f"Remove {p['name']}? Workspace assignments will be cleared. Existing keys/config lines are not deleted automatically."):return
        for w in self.cfg.data["workspaces"]:
            if w.get("git_profile_id")==p["id"]:w["git_profile_id"]=None
        self.cfg.data["git_profiles"]=[x for x in self.cfg.data["git_profiles"] if x["id"]!=p["id"]]
        self.cfg.save();self.refresh_profiles();self.refresh_workspaces()
    def setup_ssh(self):
        """Guide an SSH profile through key registration, agent loading and testing."""
        p=self.selected_profile()
        if not p:return
        if p.get("auth")!="ssh":
            messagebox.showinfo("HTTPS profile","Select an SSH profile to use this setup wizard.")
            return
        host=(p.get("host") or "github.com").strip()
        if not host or any(ch in host for ch in "/\\ \t\r\n"):
            messagebox.showerror("Invalid Git host","The profile's Git host is invalid.")
            return
        key=Path(p.get("key_path","")).expanduser()
        pub=Path(str(key)+".pub")
        win=tk.Toplevel(self);win.title("SSH setup — "+p["name"]);win.transient(self);win.grab_set()
        win.geometry("650x420");win.minsize(570,380)
        ttk.Label(win,text="Set up SSH for "+p["name"],font=("Sans",14,"bold")).pack(anchor="w",padx=16,pady=(16,4))
        ttk.Label(win,text=f"Host: {host}    •    SSH alias: {p.get('host_alias','')}",foreground="#555").pack(anchor="w",padx=16)
        status=tk.StringVar(value="Step 1 — create or use your SSH key.")
        ttk.Label(win,textvariable=status,wraplength=600).pack(anchor="w",padx=16,pady=10)
        details=tk.Text(win,height=7,wrap="word");details.pack(fill="both",expand=True,padx=16,pady=4)
        details.insert("1.0",f"Private key (keep secret): {key}\nPublic key (add to {host}): {pub}\n\nNever share the private key.")
        details.configure(state="disabled")
        def generate():
            if key.exists():
                status.set("Existing key preserved. Continue with Copy public key.");return
            key.parent.mkdir(mode=0o700,parents=True,exist_ok=True)
            result=subprocess.run(["ssh-keygen","-t","ed25519","-C",p["email"],"-f",str(key)],input="\n\n",capture_output=True,text=True,check=False)
            if result.returncode:
                messagebox.showerror("Key generation failed",result.stderr or result.stdout);return
            os.chmod(key,0o600);os.chmod(pub,0o644)
            status.set("Key generated. Copy the public key and register it with your hosting account.");self.refresh_profiles()
        def copy_public():
            if not pub.is_file():messagebox.showinfo("Public key missing","Generate the SSH key first.");return
            self.clipboard_clear();self.clipboard_append(pub.read_text(encoding="utf-8").strip());self.update()
            status.set("Public key copied. Add it to your hosting account, then return here.")
        def open_settings():
            import webbrowser
            try:
                url=ssh_key_settings_url(host)
            except ValueError as exc:
                messagebox.showerror("Invalid Git host",str(exc));return
            webbrowser.open(url);status.set(f"Add the copied public key on {url}, then return here.")
        def add_agent():
            if not key.is_file():messagebox.showinfo("Key missing","Generate or select an existing key first.");return
            if not os.environ.get("SSH_AUTH_SOCK"):
                try:
                    agent=subprocess.run(["ssh-agent","-s"],capture_output=True,text=True,check=False,timeout=10)
                    if agent.returncode:raise RuntimeError(agent.stderr.strip() or "ssh-agent could not start")
                    sock=re.search(r"SSH_AUTH_SOCK=([^;]+);",agent.stdout)
                    pid=re.search(r"SSH_AGENT_PID=([0-9]+);",agent.stdout)
                    if not sock or not pid:raise RuntimeError("ssh-agent did not return its socket and PID")
                    os.environ["SSH_AUTH_SOCK"]=sock.group(1);os.environ["SSH_AGENT_PID"]=pid.group(1)
                except (OSError,subprocess.TimeoutExpired,RuntimeError) as exc:
                    messagebox.showerror("SSH agent unavailable",f"Could not start ssh-agent: {exc}");return
            result=subprocess.run(["ssh-add",str(key)],capture_output=True,text=True,check=False,timeout=20)
            if result.returncode:messagebox.showerror("Could not add key to agent",(result.stderr or result.stdout or "ssh-add failed").strip());return
            status.set("Private key loaded into ssh-agent.")
        def apply_alias():
            if not key.is_file():messagebox.showinfo("Key missing","Generate or select the SSH key first.");return
            try:
                sshblock=render_ssh_alias_block(self.cfg.data["git_profiles"])
                backup=self.backup.create(extra_files=[HOME/".ssh"/"config"])
                SafeConfigEditor.replace_block(HOME/".ssh"/"config",SSH_BEGIN,SSH_END,sshblock);os.chmod(HOME/".ssh",0o700)
                status.set(f"SSH alias applied. Backup: {backup}")
            except Exception as exc:messagebox.showerror("Could not configure SSH",str(exc))
        def test_connection():
            if not key.is_file():messagebox.showinfo("Key missing","Generate or select the SSH key first.");return
            alias=p.get("host_alias","")
            if not alias:messagebox.showerror("Missing SSH alias","Edit this profile and set an SSH host alias first.");return
            try:
                result=subprocess.run(["ssh","-T","-o","BatchMode=yes","-o","ConnectTimeout=10",f"git@{alias}"],capture_output=True,text=True,check=False,timeout=15)
            except (OSError,subprocess.TimeoutExpired) as exc:messagebox.showerror("SSH test failed",str(exc));return
            output=((result.stdout or "")+"\n"+(result.stderr or "")).strip()
            ok="successfully authenticated" in output.lower() or "welcome to gitlab" in output.lower()
            if ok:
                status.set("SUCCESS — SSH authentication verified.");messagebox.showinfo("SSH connection verified",output[-1800:])
            else:
                status.set("Connection not verified. Check key registration, agent, host key, and alias.")
                messagebox.showwarning("SSH connection not verified",(output or "No SSH response. Check agent, host key, alias and public-key registration.")[-2200:])
        row1=ttk.Frame(win);row1.pack(fill="x",padx=16,pady=8)
        ttk.Button(row1,text="1. Generate key",command=generate).pack(side="left",padx=3)
        ttk.Button(row1,text="Copy public key",command=copy_public).pack(side="left",padx=3)
        ttk.Button(row1,text="Open host settings",command=open_settings).pack(side="left",padx=3)
        row2=ttk.Frame(win);row2.pack(fill="x",padx=16,pady=(0,14))
        ttk.Button(row2,text="Add key to agent",command=add_agent).pack(side="left",padx=3)
        ttk.Button(row2,text="Apply SSH alias",command=apply_alias).pack(side="left",padx=3)
        ttk.Button(row2,text="Test connection",command=test_connection).pack(side="left",padx=3)
        ttk.Button(row2,text="Close",command=win.destroy).pack(side="right")
        if key.is_file():status.set("Existing key detected. Copy/register the public key, load it into the agent, apply alias, then test.")
        self.refresh_profiles()
    def assign_profile(self):
        sel=self.wst.selection()
        if not sel:messagebox.showinfo("Select workspace","Select a workspace first.");return
        profiles=self.cfg.data["git_profiles"]
        if not profiles:messagebox.showinfo("No profiles","Create a Git account first.");return
        win=tk.Toplevel(self);win.title("Assign Git profile");win.transient(self);win.grab_set()
        w=next(x for x in self.cfg.data["workspaces"] if x["id"]==sel[0])
        opts=["(No profile)"]+[p["name"] for p in profiles]
        var=tk.StringVar(value=next((p["name"] for p in profiles if p["id"]==w.get("git_profile_id")),"(No profile)"))
        ttk.Label(win,text=f"Profile for {w['path']}").pack(padx=12,pady=8)
        ttk.Combobox(win,textvariable=var,values=opts,state="readonly",width=38).pack(padx=12,pady=8)
        def save():
            name=var.get();w["git_profile_id"]=next((p["id"] for p in profiles if p["name"]==name),None)
            self.cfg.save();win.destroy();self.refresh_workspaces()
        ttk.Button(win,text="Save assignment",command=save).pack(pady=10);win.wait_window()
    def do_backup(self):
        try:p=self.backup.create();self.backlog.insert("end",f"Backup created: {p}\n");messagebox.showinfo("Backup complete",str(p))
        except Exception as e:messagebox.showerror("Backup failed",str(e))

    def _run_migration_task(self,title,work,done):
        """Run export/import off the UI thread with a visible, non-blocking progress window."""
        win=tk.Toplevel(self);win.title(title);win.transient(self);win.resizable(False,False)
        ttk.Label(win,text=title,font=("Sans",11,"bold")).pack(padx=18,pady=(16,6))
        status=tk.StringVar(value="Working…");ttk.Label(win,textvariable=status,width=48).pack(padx=18)
        bar=ttk.Progressbar(win,mode="indeterminate",length=340);bar.pack(padx=18,pady=(10,16));bar.start(12)
        win.protocol("WM_DELETE_WINDOW",lambda:status.set("Still running — please wait…"))
        def report(message):
            try:self.after(0,status.set,message)
            except tk.TclError:pass
        def worker():
            try:result=(work(report),None)
            except Exception as exc:result=(None,exc)
            def finish():
                bar.stop();win.destroy();done(*result)
            try:self.after(0,finish)
            except tk.TclError:pass
        threading.Thread(target=worker,daemon=True).start()

    def export_workstation_backup(self):
        destination=filedialog.asksaveasfilename(title="Export DevPilot workstation backup",defaultextension=".devpilot.zip",filetypes=[("DevPilot workstation backup","*.devpilot.zip"),("ZIP archive","*.zip")],initialfile="devpilot-workstation-"+datetime.now().strftime("%Y%m%d")+".devpilot.zip")
        if not destination:return
        include=self.include_workspace_projects.get()
        def done(manifest,error):
            if error:messagebox.showerror("Export failed",str(error));return
            included=[item["path"] for item in manifest["items"] if item["status"]=="included"]
            skipped=[item["path"] for item in manifest["items"] if item["status"]!="included"]
            projects=f"\nProject folders: {len(manifest['workspaces'])} ({manifest['workspace_files']} files)" if include else "\nProject folders: not included"
            self.backlog.insert("end",f"Portable workstation backup: {destination}\nIncluded: {len(included)}\nSkipped/missing: {len(skipped)}{projects}\n")
            messagebox.showinfo("Export complete",f"Backup created:\n{destination}\n\nConfiguration files included: {len(included)}\nSkipped or missing: {len(skipped)}{projects}\n\nCopy this archive to the destination workstation and import it there. Private SSH keys are not included.")
        self._run_migration_task("Exporting workstation backup",lambda report:create_workstation_bundle(HOME,destination,include_workspaces=include,progress=report),done)

    def import_workstation_backup(self):
        source=filedialog.askopenfilename(title="Select DevPilot workstation backup",filetypes=[("DevPilot workstation backup","*.devpilot.zip"),("ZIP archive","*.zip")])
        if not source:return
        try:manifest,available=inspect_workstation_bundle(source)
        except Exception as exc:messagebox.showerror("Import failed",str(exc));return
        config,projects=summarize_bundle_members(available)
        preview="\n".join("  "+name for name in config) or "  (none)"
        project_lines="\n".join(f"  {name}: {count} files" for name,count in sorted(projects.items())) or "  (none)"
        if not messagebox.askyesno("Review workstation restore",f"Source machine home: {manifest.get('source_home','unknown')}\nCreated: {manifest.get('created_at','unknown')}\n\nConfiguration files ({len(config)}):\n{preview}\n\nProject folders ({len(projects)}):\n{project_lines}\n\nEvery file that will be overwritten is backed up first. Secrets already on this machine are kept. Continue?"):return
        def done(result,error):
            if error:messagebox.showerror("Import failed",str(error));return
            safety_backup,restored=result
            self.backlog.insert("end",f"Restored workstation configuration from: {source}\nFiles restored: {len(restored)}\nSafety backup: {safety_backup}\n")
            try:self.cfg=Config()
            except Exception as exc:messagebox.showerror("Configuration reload failed",str(exc));return
            self.rootvar.set(self.cfg.data["settings"]["workspace_root"])
            self.refresh_workspaces();self.refresh_profiles();self.refresh_toolkit()
            messagebox.showinfo("Import complete",f"Restored {len(restored)} files.\nSafety backup: {safety_backup}\n\nReview Git/SSH and agent integrations. Private SSH keys were not imported; transfer them separately and securely.")
        self._run_migration_task("Importing workstation backup",lambda report:restore_workstation_bundle(source,HOME,self.backup,progress=report),done)

    def _git_repository_root(self, folder):
        """Return the Git work-tree root for a folder, or None when it is not a repository."""
        folder=Path(folder).expanduser().resolve()
        result=run(["git","-C",str(folder),"rev-parse","--show-toplevel"],8)
        if result.returncode!=0 or not result.stdout.strip():
            return None
        return Path(result.stdout.strip()).resolve()

    def apply_git_to_folder(self):
        folder=filedialog.askdirectory(title="Choose project folder to configure Git identity")
        if not folder:return
        root=self._git_repository_root(folder)
        if root is None:
            messagebox.showerror("Not a Git repository",f"No Git repository was found in:\n{folder}\n\nSelect an existing Git repository first.")
            return
        profiles=self.cfg.data["git_profiles"]
        if not profiles:
            messagebox.showinfo("No Git profiles","Add a Git account profile first.")
            return
        self._apply_profile_to_repository(root,profiles)

    def apply_git(self):
        # Apply directly to the repository from which DevPilot was launched, if any.
        try:
            cwd=Path.cwd().resolve()
        except OSError:
            cwd=HOME
        repo=self._git_repository_root(cwd)
        profiles=self.cfg.data["git_profiles"]
        if not profiles:
            messagebox.showinfo("No Git profiles","Add a Git account profile first.")
            return
        if repo is not None:
            self._apply_profile_to_repository(repo,profiles)
            return
        # GUI launches often start outside the user's project; let them select it.
        self.apply_git_to_folder()

    def apply_workspace_profiles(self):
        profiles=self.cfg.data["git_profiles"]
        assigned=[w for w in self.cfg.data["workspaces"] if w.get("git_profile_id")]
        if not profiles or not assigned:
            messagebox.showinfo("Nothing to apply","Add Git profiles, assign them to workspaces, and try again.")
            return
        self._apply_workspace_git_configuration(profiles,assigned)

    def _apply_profile_to_repository(self, repo, profiles):
        names=[p["name"] for p in profiles]
        win=tk.Toplevel(self);win.title("Choose Git identity");win.transient(self);win.grab_set()
        selected=tk.StringVar(value=names[0])
        ttk.Label(win,text=f"Apply Git commit identity to repository:\n{repo}",wraplength=560).pack(padx=14,pady=(14,8))
        ttk.Label(win,text="Git profile").pack(anchor="w",padx=14)
        ttk.Combobox(win,textvariable=selected,values=names,state="readonly",width=42).pack(padx=14,pady=6)
        ttk.Label(win,text="Only this repository's local user.name and user.email will change.",wraplength=560,foreground="#555").pack(padx=14,pady=8)
        outcome={"profile":None}
        def apply():
            profile=next((p for p in profiles if p["name"]==selected.get()),None)
            if profile:
                outcome["profile"]=profile
                win.destroy()
        ttk.Button(win,text="Apply identity",command=apply).pack(pady=(2,14))
        win.wait_window()
        profile=outcome["profile"]
        if not profile:return
        if not messagebox.askyesno("Confirm Git identity",f"Set this repository's commit identity?\n\nRepository: {repo}\nName: {profile['git_name']}\nEmail: {profile['email']}"):
            return
        try:
            config_result=run(["git","-C",str(repo),"rev-parse","--git-path","config"],8)
            if config_result.returncode or not config_result.stdout.strip():
                raise RuntimeError(config_result.stderr.strip() or "Could not locate this repository's local Git config.")
            config_path=Path(config_result.stdout.strip())
            if not config_path.is_absolute():
                config_path=(repo/config_path).resolve()
            if not config_path.is_file():
                raise RuntimeError(f"Repository Git config was not found: {config_path}")
            backup=self.backup.create(extra_files=[config_path])
            rollback_copy=backup/"extra"/f"0-{config_path.name}"
            for key,value in (("user.name",profile["git_name"]),("user.email",profile["email"])):
                result=run(["git","-C",str(repo),"config","--local",key,value],8)
                if result.returncode:
                    raise RuntimeError(result.stderr.strip() or f"Could not set {key}")
            actual={}
            for key in ("user.name","user.email"):
                result=run(["git","-C",str(repo),"config","--local","--get",key],8)
                if result.returncode:
                    raise RuntimeError(result.stderr.strip() or f"Could not verify {key}")
                actual[key]=result.stdout.strip()
            if actual["user.name"]!=profile["git_name"] or actual["user.email"]!=profile["email"]:
                raise RuntimeError("Git identity verification failed.")
            self.gitstatus.config(text=f"Verified for {repo}: {actual['user.name']} <{actual['user.email']}>")
            messagebox.showinfo("Git identity applied",f"Verified successfully.\n\nRepository: {repo}\nName: {actual['user.name']}\nEmail: {actual['user.email']}\n\nBackup: {backup}\nSSH host aliases are managed separately.")
        except Exception as e:
            # Restore the repository config if application or verification failed.
            try:
                if 'rollback_copy' in locals() and rollback_copy.is_file() and 'config_path' in locals():
                    shutil.copy2(rollback_copy,config_path)
            except OSError:
                pass
            messagebox.showerror("Could not apply Git identity",str(e))

    def _apply_workspace_git_configuration(self, profiles, assigned):
        if not messagebox.askyesno("Apply configuration","Back up current config, then update managed sections in ~/.gitconfig and ~/.ssh/config? Existing unmanaged content will be preserved."):
            return
        try:
            entries=[]
            for w in assigned:
                p=next((x for x in profiles if x["id"]==w["git_profile_id"]),None)
                if p:entries.append((Path(w["path"]).expanduser().resolve(),PROFILE_DIR/(p["id"]+".gitconfig")))
            # Render (and validate) everything before touching any file.
            identity_files={p["id"]:render_git_identity_file(p["git_name"],p["email"]) for p in profiles}
            gitblock=render_git_include_block(entries)
            has_ssh=any(p["auth"]=="ssh" for p in profiles)
            sshblock=render_ssh_alias_block(profiles) if has_ssh else None
            backup=self.backup.create()
            for profile_id,content in identity_files.items():
                atomic_write(PROFILE_DIR/(profile_id+".gitconfig"),content,0o600)
            SafeConfigEditor.replace_block(HOME/".gitconfig",GIT_BEGIN,GIT_END,gitblock)
            if has_ssh:
                SafeConfigEditor.replace_block(HOME/".ssh"/"config",SSH_BEGIN,SSH_END,sshblock)
                os.chmod(HOME/".ssh",0o700)
            self.gitstatus.config(text=f"Applied workspace Git/SSH configuration. Backup: {backup}")
            messagebox.showinfo("Applied",f"Workspace Git conditional includes and SSH host aliases updated.\nBackup: {backup}\n\nFor SSH remotes, use the generated Host alias, e.g. git@github-work:owner/repo.git.\nFor HTTPS, use a secure credential helper; no token/password was saved.")
        except Exception as e:
            messagebox.showerror("Could not apply",str(e))

if __name__=="__main__":
    App().mainloop()
