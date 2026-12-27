# MySkills · Primeiros passos

[Página inicial](../../README.md) · [Baixar o MySkills 1.0.5](https://github.com/HankLei818/MySkills/releases/tag/v1.0.5) · [Vídeo com legendas em português](https://hanklei818.github.io/MySkills/?cc=pt-BR#watch)

O agente disse que todos os testes passaram. Quando ele conseguiu carregar a skill de testes? No MySkills, você pode rever a pergunta, o que o agente registrou sobre cada skill e a resposta final de cada turno. Dá para consultar as conversas offline, sem conta nem chave de API.

<a name="1-escolha-o-arquivo-do-seu-sistema"></a>
## Escolha o arquivo do seu sistema

Baixe o arquivo do seu sistema e a [lista de hashes SHA-256](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/SHA256SUMS). Na pasta de downloads, execute o comando da tabela e compare o resultado com a linha do mesmo arquivo na lista. Se os valores forem diferentes, não abra o arquivo.

| Sistema | Verificação | Depois de conferir o SHA-256 |
| --- | --- | --- |
| Mac com Apple Silicon | `shasum -a 256 MySkills-macOS.dmg` | Abra a imagem de disco, arraste `MySkills.app` para Aplicativos e ejete a imagem. O app tem assinatura local e não passou pela notarização da Apple. |
| Windows x64 | No PowerShell, `Get-FileHash .\MySkills-Windows-x64.exe -Algorithm SHA256` | Abra `MySkills-Windows-x64.exe`. O arquivo não tem assinatura do fornecedor. Se faltar `VCRUNTIME140.dll`, consulte as [notas da versão](https://github.com/HankLei818/MySkills/releases/tag/v1.0.5). |
| Linux x64 | `sha256sum MySkills-Linux-x64.tar.gz` | É preciso ter glibc 2.39 ou superior, OpenGL e X11 ou Wayland. Extraia o arquivo e execute `./myskills`. |

Se tiver dúvidas sobre a origem do arquivo, mantenha as proteções do sistema ativas e [compile o código-fonte](../guide.md#build-from-source).

<a name="5-configure-suas-fontes"></a>
## Abra uma conversa sua

1. Abra o MySkills. Se a tela de boas-vindas estiver em inglês, selecione **Português (Brasil)** no canto superior direito. Clique em **Começar**.
2. Ao lado de **Logs de sessão**, clique em **Escolher fontes**. Marque os agentes que quer consultar e clique em **Concluir**. Por padrão, entram os logs modificados nos últimos 30 dias. As pastas de skills são selecionadas à parte.
3. Clique em **Avançar**. Para trabalhar offline, escolha **Deixar desativado** em **Assistente de IA** e clique em **Iniciar varredura**.
4. Use `⌘2` ou `Ctrl+2` para abrir **Rever sessões**. Busque pelo nome do projeto e clique no título da sessão. Se o texto estiver oculto, clique em **Mostrar diálogo**.

<a name="7-se-uma-sessão-não-aparecer"></a>
## Se uma sessão não aparecer

Escolha **Todas as sessões** e confira o período e as permissões em **Configurações → Fontes e acesso**. O MySkills precisa ter acesso ao log original para mostrar as respostas. Se faltar uma pergunta no meio da conversa, selecione **Todos os turnos** em **Conversa**. [Formatos de log compatíveis](../guide.md#compatibility)

<a name="2-experimente-sem-usar-seu-histórico"></a>
## Experimente sem usar seu histórico

Baixe [demo.py](https://github.com/HankLei818/MySkills/releases/download/v1.0.5/demo.py). No Windows e no Linux, salve o script na pasta do executável. Abra o terminal na pasta do script e rode o comando do seu sistema. Só a demonstração precisa do Python 3.8 ou superior.

- macOS — `python3 demo.py --binary /Applications/MySkills.app --language pt-BR`
- Windows — `py -3 demo.py --language pt-BR`
- Linux — `python3 demo.py --language pt-BR`

O script cria logs fictícios e os apaga quando você fecha o app normalmente. Ele não executa os testes da loja. [Mais sobre a demonstração](../demo.md)

<a name="3-investigue-uma-cobrança-de-frete"></a>
## Investigue uma cobrança de frete

Em **Rever sessões**, abra **Corrigir o frete grátis a partir de US$ 50**. Se o título não aparecer, busque por `#552b04`. Por que a loja cobrou US$ 5 de frete numa compra de US$ 50? A primeira resposta mostra que a regra `> 50` excluía o valor exato do limite.

![Conversa fictícia da loja Paper Kite na interface em inglês](../../assets/replay.png)

No turno 2, **Falha no pedido** ao lado de `cart-tests` indica que o agente tentou carregar a skill e não conseguiu. A resposta diz que nenhum teste foi executado. Clique em **Skill carregada no turno 3** para ver quando a skill foi carregada. Só no turno 4 o agente diz que os três testes passaram. Para saber se passaram mesmo, consulte a saída dos testes.

<a name="4-entenda-os-registros-de-uso"></a>
## Entenda os registros de uso

Em **Por skill**, procure **Carregada** ao lado de `checkout-audit`. Compare com a sessão **Check guest checkout** do FreeHand. Ali, o log registra o pedido de leitura do arquivo, mas não informa se deu certo. Por isso aparece **Leitura inferida**. A **Linha do tempo** leva você de volta a cada turno.

<a name="6-cuide-dos-dados-compartilhados"></a>
## Cuide dos dados compartilhados

O índice local guarda caminhos e metadados. Confira os títulos e caminhos antes de compartilhar a tela. A análise por IA pode enviar dados ao serviço configurado e gerar cobranças. Verifique os arquivos e a visibilidade do repositório antes de ativar a sincronização com Git ou os backups agendados.

[Relate um bug](https://github.com/HankLei818/MySkills/issues/new/choose) com um exemplo fictício. [Comunique falhas de segurança em particular](https://github.com/HankLei818/MySkills/security/advisories/new). Não anexe logs reais, bancos de dados nem credenciais.
