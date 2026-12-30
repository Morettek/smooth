# Smooth com o módulo do ar-condicionado

Esta é a versão do Smooth com o controle do ar-condicionado Samsung pela SmartThings: a ilha na barra (temperatura com − e +,
modo e se está girando), o painel com todas as funções e os agendamentos, que ficam no próprio aparelho e aparecem no app
SmartThings.

## Como as atualizações chegam

- O branch `smooth-ar` é o módulo: a versão oficial do Smooth em que ele foi escrito, mais os commits do ar-condicionado.
- Todo dia o fluxo `ac-release` (em `.github/workflows/ac-release.yml`, no branch `main`) olha se saiu uma versão nova do
  Smooth em `fursonek/smooth`. Se saiu, aplica o módulo em cima dela, roda os testes do Smooth no Windows, compila e publica
  a versão aqui em *Releases*, com o mesmo número da oficial.
- O Smooth instalado a partir daqui procura versões novas neste repositório (o endereço entra na hora de compilar, pela
  variável `SMOOTH_REPO`), então ele mesmo oferece a atualização, já com o ar-condicionado.
- Se o Smooth mudar justo onde o módulo se encaixa, o fluxo não publica nada e abre uma *issue* dizendo quais arquivos
  precisam de ajuste. A versão instalada continua funcionando.

## Onde fica o módulo

Quase tudo está em arquivos só dele:

| Arquivo | O que faz |
| --- | --- |
| `crates/core/src/ac.rs` | O que a SmartThings diz do aparelho, os comandos, os agendamentos (com testes) |
| `crates/core/src/ac_lang/*.txt` | As traduções do módulo, separadas das do Smooth |
| `crates/platform/src/ac_net.rs` | Pedidos HTTPS com a chave, e a chave guardada com a criptografia do Windows |
| `crates/shell/src/climate.rs` | A conversa com a SmartThings, num processo à parte, e o estado do módulo |
| `crates/shell/src/ac_app.rs` | O que o programa faz com cliques, respostas e horários |
| `crates/shell/src/views/ac_bar.rs`, `ac_widgets.rs`, `ac_settings.rs` | A ilha, o painel e a página nas configurações |

Nos arquivos do Smooth há só ganchos curtos, cada um marcado com o comentário `Air conditioner module`. Para ver todos:

```
git grep -n "Air conditioner module"
```

Um idioma sem tradução do módulo mostra o texto em inglês.
