# MySkills · Primeiros passos

[Página inicial](../../README.md) · [Baixar o MySkills 1.4.0](https://github.com/HankLei818/MySkills/releases/tag/v1.4.0) · [Vídeo com legendas em português](https://hanklei818.github.io/MySkills/?cc=pt-BR#watch)

O agente disse que todos os testes passaram. Quando ele conseguiu carregar a skill de testes? No MySkills, você pode rever a pergunta, o que o agente registrou sobre cada skill e a resposta final de cada turno. Dá para consultar as conversas offline, sem conta nem chave de API.

<a name="1-escolha-o-arquivo-do-seu-sistema"></a>
## Escolha o arquivo do seu sistema

Baixe o arquivo do seu sistema e a [lista de hashes SHA-256](https://github.com/HankLei818/MySkills/releases/download/v1.4.0/SHA256SUMS). Na pasta de downloads, execute o comando da tabela e compare o resultado com a linha do mesmo arquivo na lista. Se os valores forem diferentes, não abra o arquivo.

| Sistema | Verificação | Depois de conferir o SHA-256 |
| --- | --- | --- |
| Mac com Apple Silicon | `shasum -a 256 MySkills-macOS.dmg` | Abra a imagem de disco, arraste `MySkills.app` para Aplicativos e ejete a imagem. O app tem assinatura local e não passou pela notarização da Apple. |
| Windows x64 | No PowerShell, `Get-FileHash .\MySkills-Windows-x64.exe -Algorithm SHA256` | Abra `MySkills-Windows-x64.exe`. O arquivo não tem assinatura do fornecedor. Se faltar `VCRUNTIME140.dll`, consulte as [notas da versão](https://github.com/HankLei818/MySkills/releases/tag/v1.4.0). |
| Linux x64 | `sha256sum MySkills-Linux-x64.tar.gz` | É preciso ter glibc 2.39 ou superior, OpenGL e X11 ou Wayland. Extraia o arquivo e execute `./myskills`. |

Se tiver dúvidas sobre a origem do arquivo, mantenha as proteções do sistema ativas e [compile o código-fonte](../guide.md#build-from-source).

<a name="5-configure-suas-fontes"></a>
## Abra uma conversa sua

1. Clique em **Revisar minhas sessões** e escolha um cliente.
2. Escolha o período. O padrão é de 30 dias. Marque as pastas de skills se também quiser conferir a instalação.
3. Clique em **Confirmar e analisar**. No painel, abra uma falha ou uma tarefa recente.
4. Use `⌘2` ou `Ctrl+2` para abrir **Rever sessões**. Busque pelo nome do projeto e clique no título da sessão. Se o texto estiver oculto, clique em **Mostrar diálogo**.

<a name="7-se-uma-sessão-não-aparecer"></a>
## Se uma sessão não aparecer

Escolha **Todas as sessões** e confira o período e as permissões em **Configurações → Fontes e acesso**. O MySkills precisa ter acesso ao log original para mostrar as respostas. Se faltar uma pergunta no meio da conversa, selecione **Todos os turnos** em **Conversa**. [Formatos de log compatíveis](../guide.md#compatibility)

<a name="2-experimente-sem-usar-seu-histórico"></a>
## Experimente sem usar seu histórico

Clique em **Ver demonstração** na tela inicial ou na ajuda. O exemplo começa no turno 2 sem acessar suas pastas. As três sessões são apagadas ao sair. O [script Python](../demo.md) é opcional para conferir a instalação no terminal.

A demonstração usa registros fictícios e não executa os testes da loja.

<a name="3-investigue-uma-cobrança-de-frete"></a>
## Investigue uma cobrança de frete

Por que a loja cobrou US$ 5 de frete numa compra de US$ 50? A primeira resposta mostra que a regra `> 50` excluía o valor exato do limite.

![Conversa fictícia da loja Paper Kite na interface em inglês](../../assets/replay.png)

No turno 2, **Falha no pedido** ao lado de `cart-tests` indica que o agente tentou carregar a skill e não conseguiu. A resposta diz que nenhum teste foi executado. Clique em **Skill carregada no turno 3** para ver quando a skill foi carregada. Só no turno 4 o agente diz que os três testes passaram. Para saber se passaram mesmo, consulte a saída dos testes.

<a name="4-entenda-os-registros-de-uso"></a>
## Entenda os registros de uso

Em **Por skill**, procure **Carregada** ao lado de `checkout-audit`. Compare com a sessão **Compra sem conta** do FreeHand. Ali, o log registra o pedido de leitura do arquivo, mas não informa se deu certo. Por isso aparece **Leitura inferida**. A **Linha do tempo** leva você de volta a cada turno.

<a name="6-cuide-dos-dados-compartilhados"></a>
## Confira uma falha ou um link quebrado

Clique em um número do painel para abrir a lista de falhas, links quebrados, cópias idênticas ou versões com o mesmo nome. Busque pelo projeto ou cliente e volte ao turno original. Se você corrigiu um link, marque-o para revisão e verifique o local de origem.

## Teste uma alteração

Em **Verificar alteração**, use dois casos. O primeiro deve recuperar o total de uma tabela. O segundo deve manter os cabeçalhos mesmo sem linhas. Confira o número de solicitações antes do envio. Em **Melhorias**, compare os resultados e confira o agente escolhido e o local da versão anterior. Só entram na contagem as novas tarefas em que o agente carregou a versão em teste.

Em **Experimentos → Revisão offline**, abra o [exemplo de frete](../../examples/review/README.md). No pedido de US$ 49,99, o rascunho não cobrou frete. Selecione **#2** para comparar os resultados. Confira o resumo em Markdown antes de copiá-lo. Nenhuma conta é necessária.

## Troque de computador

Em **Backup e sincronização → Trocar de dispositivo**, escolha as habilidades que quer levar pelo Git. Guarde as revisões e os experimentos em uma cópia privada do espaço de trabalho. No novo computador, cada habilidade recuperada fica como rascunho. Confira se faltam scripts ou se já existe uma pasta com o mesmo nome antes de confirmar a instalação.

Se você fez alterações nos dois computadores, compare os arquivos com a versão comum e salve os que quiser em um novo rascunho. Depois de reiniciar, abra **Progresso da migração** para ver o que falta. [Guia em inglês](../guide.md#move-to-another-device)

## Cuide dos dados compartilhados

O índice local guarda caminhos e metadados. Confira os títulos e caminhos antes de compartilhar a tela. A análise por IA pode enviar dados ao serviço configurado e gerar cobranças. Verifique os arquivos e a visibilidade do repositório antes de ativar a sincronização com Git ou os backups agendados.

[Relate um bug](https://github.com/HankLei818/MySkills/issues/new/choose) com um exemplo fictício. [Comunique falhas de segurança em particular](https://github.com/HankLei818/MySkills/security/advisories/new). Não anexe logs reais, bancos de dados nem credenciais.
