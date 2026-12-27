# MySkills 시작하기

[프로젝트 홈](../../README.md) · [1.0.5 다운로드](https://github.com/HankLei818/MySkills/releases/tag/v1.0.5) · [한국어 자막으로 데모 보기](https://hanklei818.github.io/MySkills/?cc=ko#watch)

에이전트가 테스트를 모두 통과했다고 답했습니다. 그 전에 테스트 스킬을 제대로 불러왔을까요? MySkills에서 각 턴의 질문, 스킬 사용 기록, 최종 답변을 함께 확인하세요. 오프라인에서도 계정이나 API 키 없이 사용할 수 있습니다.

## 설치하기

운영체제에 맞는 파일과 [SHA256SUMS](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/SHA256SUMS)를 받으세요. 다운로드 폴더에서 아래 명령을 실행한 뒤 같은 파일 이름 옆에 적힌 값과 비교하세요. 값이 다르면 파일을 열지 마세요.

| 운영체제 | SHA-256 확인 명령 | 확인 후 설치 및 실행 |
| --- | --- | --- |
| Apple Silicon Mac | `shasum -a 256 MySkills-macOS.dmg` | 디스크 이미지를 열고 `MySkills.app`을 응용 프로그램 폴더로 드래그한 뒤 이미지를 꺼내세요. 로컬 서명만 있고 Apple 공증은 없습니다. |
| Windows x64 | PowerShell에서 `Get-FileHash .\MySkills-Windows-x64.exe -Algorithm SHA256` | 게시자 서명이 없는 실행 파일입니다. 실행할 때 `VCRUNTIME140.dll`이 없다는 메시지가 나오면 [릴리스 안내](https://github.com/HankLei818/MySkills/releases/tag/v1.0.5)를 확인하세요. |
| Linux x64 | `sha256sum MySkills-Linux-x64.tar.gz` | glibc 2.39 이상, OpenGL, X11 또는 Wayland, 한글 글꼴이 필요합니다. 압축을 풀고 `./myskills`를 실행하세요. |

파일 출처가 불분명하면 운영체제의 보호 기능을 그대로 두고 [소스에서 빌드하는 방법](../guide.md#build-from-source)을 확인하세요.

## 내 작업에 적용하기

1. MySkills를 여세요. 화면이 영어로 나오면 오른쪽 위에서 **한국어**를 선택한 뒤 **시작하기**를 누르세요.
2. **세션 로그** 옆의 **출처 선택**을 누르고 원하는 에이전트를 고른 뒤 **완료**를 누르세요. 기본값은 최근 30일 동안 수정된 로그입니다. 스킬 폴더는 따로 선택합니다.
3. **다음**을 누르세요. 오프라인에서 사용하려면 **AI 도우미**에서 **지금은 사용 안 함**을 선택하고 **스캔 시작**을 누르세요.
4. `⌘2` 또는 `Ctrl+2`로 **세션 다시 보기**를 여세요. 프로젝트 이름으로 검색해 세션 제목을 누르세요. 본문이 안 보이면 **문답 보기**를 누르세요.

세션이 안 보이면 **모든 세션**으로 바꾸고 **설정 → 출처 및 권한**에서 기간과 원본 로그 접근 권한을 확인하세요. 중간 질문이 빠졌다면 **대화**에서 **모든 턴**을 선택하세요. [지원하는 로그 형식](../guide.md#compatibility)

## 개인 기록 없이 체험하기

[demo.py](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/demo.py)를 받으세요. Windows와 Linux에서는 실행 파일과 같은 폴더에 저장하세요. 스크립트가 있는 폴더에서 터미널을 열고 아래 명령을 실행하세요. Python 3.8 이상은 데모에만 필요합니다.

- macOS — `python3 demo.py --binary /Applications/MySkills.app --language ko`
- Windows — `py -3 demo.py --language ko`
- Linux — `python3 demo.py --language ko`

**50달러 이상 무료 배송 오류 수정**을 여세요. 제목이 안 보이면 `#552b04`를 검색하세요. 50달러 주문에 왜 배송비가 5달러나 붙었을까요? 첫 번째 답변을 보면 조건이 `> 50`이라 정확히 50달러인 주문이 빠졌습니다.

![가상의 Paper Kite 쇼핑몰 대화를 영어 화면에서 다시 보는 예시](../../assets/replay.png)

두 번째 턴에서 `cart-tests` 옆에 **요청 실패**가 보입니다. 에이전트는 테스트를 실행하지 못했다고 답했습니다. **3번째 턴에서 스킬 로드됨**를 눌러 보세요. **로드됨**은 스킬을 불러왔다는 뜻입니다. 네 번째 턴에서 에이전트가 테스트 결과를 어떻게 설명했는지 읽어 보세요.

**스킬 개요**에서 두 스킬을 비교하고 **타임라인**에서 특정 턴으로 이동할 수 있습니다. FreeHand의 **Check guest checkout**에는 파일 읽기 요청만 있고 성공 여부는 남아 있지 않아 **읽기 추정**으로 표시됩니다.

[데모](../demo.md)는 가상의 로그를 만들고 앱을 정상 종료할 때 삭제합니다. 실제 쇼핑몰 테스트는 실행하지 않습니다.

## 데이터 공유 전 확인하기

로컬 색인에는 파일 경로와 메타데이터가 남습니다. 화면을 공유하기 전에 제목과 경로를 확인하세요. AI 분석은 외부 서비스에 데이터를 보내고 계정 사용량을 소모할 수 있습니다. Git 동기화나 예약 백업을 켜기 전에 저장소 공개 범위와 파일 목록을 확인하세요.

[버그 신고](https://github.com/HankLei818/MySkills/issues/new/choose)에는 가상의 예제만 사용하세요. 보안 문제는 [비공개로 신고](https://github.com/HankLei818/MySkills/security/advisories/new)하세요. 실제 로그, 스킬 본문, 데이터베이스, 인증 정보는 첨부하지 마세요.
