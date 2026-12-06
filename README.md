# termhop

PuTTY를 실행하도록 되어 있는 런처(웹 접속 버튼, 접속 관리 도구 등)에서 넘어오는 인자를 그대로 받아,
**WezTerm** 또는 **Windows Terminal**의 새 탭에서 세션을 엽니다. 실제 접속은 PuTTY의 명령줄 버전인
**plink**가 하므로, PuTTY로 되던 접속은 그대로 됩니다.
설정에서 **[dusktty](https://github.com/hyunhonoh/dusktty)**를 고르면 plink 없이 dusktty가 직접 접속합니다. 원하면 dusktty 안에서 plink로도 열 수 있습니다(아래 "dusktty로 열기").

```
런처 ──(-l user -P 22 -pw ... host)──▶ termhop ──▶ WezTerm 새 탭 ─▶ plink -ssh -l user -P 22 ... host
```

- 이미 열린 WezTerm 창이 있으면 탭으로 추가하고, 없으면 새 창을 엽니다.
- 인자는 손대지 않고 plink에 넘깁니다(`-l`, `-P`, `-pw`, `-i`, `-load`, `-L` 등). 프로토콜 옵션이 없으면 `-ssh`만 붙이고,
  PuTTY의 `@세션이름` 표기는 `-load 세션이름`으로 바꿉니다.
- 의존성 없는 작은 실행 파일 하나입니다.

## 설치

1. [Releases](https://github.com/hyunhonoh/termhop/releases)에서 `termhop-v<버전>-windows-x64.exe`를 받아
   원하는 폴더에 두고 `termhop.exe`로 이름을 바꿉니다.
   - 처음 실행할 때 "Windows의 PC 보호" 창이 뜨면 **추가 정보 → 실행**을 누르거나, 파일 속성에서 **차단 해제**를 체크합니다.
2. plink와 터미널을 설치합니다.
   ```
   winget install PuTTY.PuTTY
   winget install wez.wezterm
   ```
   Windows Terminal은 Windows 11에 기본으로 들어 있습니다.

## 연결하기

런처가 PuTTY를 부르는 방식에 맞춰 termhop을 대신 부르게 하면 됩니다.

- **런처 설정에 실행 파일 경로 항목이 있으면**: `termhop.exe` 경로로 바꿉니다.
- **런처가 정해진 경로의 실행 파일을 부르면**: 그 파일을 다른 이름으로 바꿔 두고(예: `putty.exe` → `putty-original.exe`),
  `termhop.exe`를 그 자리에 원래 이름으로 복사합니다.
  이 경우 설정 파일은 `%APPDATA%\termhop\termhop.conf`에 두는 것을 권장합니다(Program Files는 쓰기 권한이 필요).
- **URL 프로토콜로 실행되면**: 해당 레지스트리 명령의 실행 파일을 `termhop.exe`로 바꿉니다.

**되돌리기**: 위에서 바꾼 경로, 파일 이름, 레지스트리 값을 원래대로 돌려놓으면 PuTTY로 돌아갑니다.

## 처음 접속할 때

- 처음 접속하는 서버는 탭 안에서 plink가 `Store key in cache? (y/n, ...)`를 묻습니다. `y`를 누르면 됩니다.
  PuTTY로 이미 접속했던 서버는 같은 기록을 쓰므로 묻지 않습니다.
- **WezTerm은 기본 설정에서 접속이 끝나면 탭을 바로 닫습니다.** 접속에 실패했을 때 메시지를 보려면
  `wezterm.lua`에 다음 줄을 추가하세요.
  ```lua
  config.exit_behavior = "CloseOnCleanExit"
  ```
- **탭이 열렸다가 바로 닫히면**: 위 설정을 넣고 다시 접속해 메시지를 확인하세요.
  `unknown option "-no-antispoof"`가 보이면 plink가 0.71보다 오래된 것입니다.
  `winget upgrade PuTTY.PuTTY`로 업데이트하거나, 설정에 `access_prompt = on`을 적으세요.

## dusktty로 열기

`termhop.conf`에 `terminal = dusktty`를 적으면 plink 대신 dusktty의 내장 SSH로 접속합니다.
인자는 그대로 넘기고, 접속할 때마다 dusktty 창이 새로 열립니다(이미 열린 창에 탭으로 붙지 않음).
dusktty가 PATH에 있어도 이 줄이 없으면 쓰지 않습니다(기본은 WezTerm).

1. [dusktty Releases](https://github.com/hyunhonoh/dusktty/releases)에서 `dusktty-<버전>-windows-x64.zip`을 받아,
   안의 `dusktty.exe`를 **`termhop.exe`와 같은 폴더**에 복사합니다. termhop은 PATH와 이 폴더에서 dusktty를 찾습니다.
   다른 곳에 두려면 설정에 `dusktty = <경로>`를 적습니다. zip은 버전마다 폴더 이름이 달라서, 압축을 푼 폴더를
   가리키면 업데이트할 때마다 경로를 고쳐야 합니다.
2. dusktty의 Windows판은 미리보기이고 서명되지 않았습니다. 처음 한 번은 `dusktty.exe`를 직접 실행해
   "Windows의 PC 보호" 창에서 **추가 정보 → 실행**을 눌러 두세요.

접속할 때:

- 처음 접속하는 서버는 dusktty 창 안에서 서버 키를 보여 주고 `y/n`을 묻습니다. 키는 PuTTY 기록이 아니라
  `%USERPROFILE%\.ssh\known_hosts`(Windows OpenSSH와 같은 파일)에 남으므로, PuTTY로만 접속했던 서버도 한 번은 다시 묻습니다.
- `-pw`가 없으면 Pageant·Windows OpenSSH 에이전트와 `~\.ssh`의 키를 먼저 써 보고, 안 되면 창 안에서 비밀번호를 묻습니다.
- `%USERPROFILE%\.ssh\config`가 적용되므로, 거기 있는 `Host` 항목이 사용자 이름이나 실제 주소를 바꿀 수 있습니다.

dusktty의 내장 SSH가 받는 옵션은 `-l`, `-pw`, `-P`, `[사용자@]호스트`뿐입니다(`-ssh`, `-batch` 같은 plink 조정 옵션은 무시).
저장된 세션(`@이름`, `-load`), 키 파일(`-i`), 포트 전달(`-L`) 등이 넘어오면 dusktty를 띄우지 않고 오류 창으로 알립니다.

### dusktty 안에서 plink로 열기

런처가 저장된 세션·키 파일(`-i`)·포트 전달 등을 넘기거나, PuTTY의 서버 키 기록을 그대로 쓰고 싶으면
`dusktty_ssh = plink`를 적습니다. dusktty 창 안에서 plink가 실행되어 WezTerm·Windows Terminal과 똑같이
모든 인자를 받습니다(PuTTY 설치 필요).

- 이때는 Windows 콘솔(ConPTY)을 거치므로, `screen` 같은 전체 화면 프로그램은 내장 SSH보다 줄이 어긋날 수 있습니다.
- 처음 접속하는 서버는 plink가 `Store key in cache?`를 묻습니다(위 "처음 접속할 때"와 같음).
- dusktty 0.1.11 이상을 쓰세요. 그보다 오래된 dusktty는 이렇게 연 창을 닫거나 끝낼 때 dusktty가 저장해 둔 창 배치(다음 실행 때
  되살리는 창)를 지우거나 이 창으로 덮어씁니다.
- plink가 5초 안에 실패로 끝나면 dusktty가 창을 닫지 않고 메시지를 남겨 둡니다. 비밀번호를 여러 번 틀리는 등
  5초가 지난 뒤 끝나면 창이 바로 닫힙니다.

```ini
terminal = dusktty
dusktty_ssh = plink
```

## 설정 (선택)

`termhop.exe`와 같은 폴더, 또는 `%APPDATA%\termhop\`에 `termhop.conf`를 **UTF-8**로 저장합니다.
설정 파일이 없으면 PATH와 기본 설치 경로에서 프로그램을 찾고 WezTerm을 씁니다.

```ini
# wezterm(기본), wt 또는 dusktty
terminal = wezterm

# terminal = dusktty일 때 접속 방식: builtin(기본, dusktty 내장 SSH) 또는 plink
# dusktty_ssh = plink

# 로그인 뒤 "Press Return to begin session"에서 Enter를 눌러야 세션이 시작되게 하려면 on
# (기본 off: PuTTY처럼 바로 들어갑니다. plink로 접속할 때만 적용)
# access_prompt = on

# 자동으로 못 찾을 때만 경로를 적습니다
# plink = C:\Program Files\PuTTY\plink.exe
# wezterm = C:\Program Files\WezTerm\wezterm.exe
# wt = C:\Users\me\AppData\Local\Microsoft\WindowsApps\wt.exe
# dusktty = C:\Tools\dusktty\dusktty.exe
```

## 확인

`termhop.exe`를 인자 없이 실행하면 사용법과 설정 파일 위치가 나옵니다.

`--termhop-dry-run`을 붙이면 실행하지 않고 실행할 명령만 보여 줍니다(`-pw` 값은 `****`로 표시).

```
termhop --termhop-dry-run -l user -P 22 example.com
```

그다음 `Win+R`에서 `termhop.exe -l 사용자 서버주소`를 실행해 탭이 열리는지 보고, 런처에 연결합니다.

## 빌드

```
cargo build --release
```

Windows 실행 파일은 GitHub Actions(`.github/workflows/build.yml`)에서도 만들어집니다.
`v*` 태그를 푸시하면 Releases에 `termhop-v<버전>-windows-x64.exe`가 첨부됩니다.

## 라이선스

MIT
