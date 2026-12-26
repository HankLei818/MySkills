# MySkills · Primeiros passos

[Página inicial](../../README.md) · [Idiomas](../languages.md) · [Baixar a versão 1.0.3](https://github.com/HankLei818/MySkills/releases/tag/v1.0.3) · [Assistir ao vídeo em inglês](https://github.com/HankLei818/MySkills/releases/download/v1.0.3/MySkills-demo-en.mp4)

O agente conseguiu carregar a skill de testes antes de dizer que corrigiu o problema? O MySkills é um aplicativo de desktop para quem usa agentes de programação ou mantém arquivos `SKILL.md`. Você pode rever a pergunta, as skills envolvidas e a resposta final de cada rodada sem procurar esses trechos em vários arquivos de log.

O aplicativo abre em inglês na primeira vez. Escolha **Português (Brasil)** na tela de boas-vindas ou em **Settings → Appearance → Language**. A mudança é imediata e fica salva neste espaço de trabalho. Perguntas, respostas, nomes de skills e código permanecem no idioma original.

![Conversa fictícia da loja Paper Kite com a pergunta, as skills e a resposta de cada rodada](../../assets/replay.png)

## 1. Escolha o arquivo do seu sistema

| Sistema | Arquivo e instruções |
| --- | --- |
| macOS com Apple Silicon | Descompacte `MySkills-macOS.zip` e abra `MySkills.app`. O aplicativo tem assinatura local e não passou pela notarização da Apple. |
| Windows x64 | Abra `MySkills-Windows-x64.exe` na área de trabalho. |
| Linux x64 | Extraia `MySkills-Linux-x64.tar.gz` e execute `./myskills`. É preciso ter X11 ou Wayland, OpenGL. Para caracteres asiáticos, instale uma fonte como Noto Sans CJK. |

Antes de abrir o programa, compare o SHA-256 do arquivo baixado com a linha correspondente em `SHA256SUMS` da mesma versão. Use `shasum -a 256` no macOS, `Get-FileHash` no PowerShell ou `sha256sum` no Linux, seguido do nome do arquivo. Se os valores forem diferentes, interrompa a instalação.

## 2. Experimente sem usar seu histórico

Para compilar o aplicativo, instale a versão estável do Rust, o Cargo e as ferramentas de compilação de C/C++. Consulte os pacotes do Ubuntu no [fluxo de compilação](../../.github/workflows/native.yml). Abra um terminal na raiz do código-fonte. A demonstração usa apenas a biblioteca padrão do Python 3.8 ou superior.

```sh
cargo build --release --locked
python3 scripts/demo.py --check
python3 scripts/demo.py --language pt-BR
```

Se você já baixou o executável, pule a primeira linha e acrescente `--binary CAMINHO` aos dois comandos do Python. Outra opção é salvar [demo.py](../../scripts/demo.py) ao lado do executável e rodar `python3 demo.py --language pt-BR`. No Windows, troque `python3` por `py -3`. O parâmetro `--check` verifica os dados de exemplo sem abrir uma janela. O último comando inicia o aplicativo com um perfil temporário. Use só as fontes de exemplo e deixe as conexões externas desativadas. Ao encerrar o aplicativo normalmente, o script apaga o perfil.

## 3. Investigue uma cobrança de frete

Em **Rever sessões**, clique em **Corrigir o frete grátis a partir de US$ 50**. A loja fictícia Paper Kite cobrou 5 dólares de frete em uma compra de 50 dólares. Em **Conversa**, a primeira resposta mostra que a condição `>` excluía o valor exato do limite.

Na segunda rodada, **Falha no pedido** indica que a solicitação de `cart-tests` falhou. Clique em **Recuperação no turno 3** para ver o carregamento bem-sucedido na terceira rodada. Só na quarta resposta o agente relata o resultado dos testes com três valores de compra. O exemplo reproduz registros fictícios, sem executar o código de uma loja.

## 4. Entenda os registros de uso

A **Biblioteca** usa 24 regras para localizar diretórios pessoais. O MySkills também lê os logs de sessão de oito agentes, entre eles Codex, Claude Code e Pi. A cobertura varia conforme a versão e o histórico disponível. Ter um arquivo instalado não garante que o agente o tenha usado.

Em **Por skill**, **Carregada** indica que o carregamento foi confirmado. **Leitura inferida** indica uma provável leitura sem confirmação correspondente. Use **Linha do tempo** para voltar à pergunta e avaliar a resposta por conta própria.

## 5. Configure suas fontes

Abra o MySkills diretamente. Em **Escopo**, escolha as pastas de skills e os logs de cada agente. Por padrão, entram os logs alterados nos últimos 30 dias. As pastas de projetos exigem uma seleção à parte. Você pode pular **Assistente de IA** e clicar em **Iniciar varredura** para iniciar a indexação local.

Use `⌘2` ou `Ctrl+2` para abrir as sessões e `⌘K` ou `Ctrl+K` para pesquisar. As setas para a esquerda e para a direita percorrem as rodadas filtradas.

## 6. Cuide dos dados compartilhados

O índice local guarda caminhos de arquivos e metadados. Evite compartilhá-lo e revise as capturas de tela antes de publicá-las. As perguntas e respostas são lidas por página quando você abre a conversa. A sincronização com Git, as consultas a repositórios e a análise opcional com um agente podem enviar dados a serviços externos. Confira o destino e o conteúdo antes de confirmar. As solicitações ao modelo podem gerar cobranças.

## 7. Se uma sessão não aparecer

Confira **Configurações → Fontes e acesso**, amplie o período e refaça a indexação. Exiba todas as sessões para incluir as que não têm eventos de skills. Clique em **Mostrar diálogo** para mostrar as perguntas e respostas.

Veja o [guia completo](../guide.md) e a [demonstração](../demo.md), em inglês. Para [relatar um problema](https://github.com/HankLei818/MySkills/issues/new/choose), inclua sistema, versão e passos com dados fictícios. Para falhas de segurança, siga a [política de segurança](../../SECURITY.md).
