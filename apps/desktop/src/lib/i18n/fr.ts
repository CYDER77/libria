import type { Messages } from './en'

/** Every user-visible text of the UI, in French. */
export const fr: Messages = {
  app: {
    name: 'LibrIA',
  },
  language: {
    label: 'Langue',
  },
  model: {
    choose: 'Choisir un modèle…',
    change: 'Changer de modèle',
    fileFilter: 'Modèles GGUF',
    emptyTitle: 'Choisissez un modèle pour commencer',
    emptyBody:
      'LibrIA fonctionne entièrement sur votre ordinateur. Téléchargez un modèle de conversation (instruct) depuis Hugging Face, ou utilisez un fichier GGUF ou un modèle safetensors que vous avez déjà.',
    loading: (file) => `Chargement de ${file}…`,
    ready: 'Le modèle est prêt. Écrivez votre premier message.',
    none: 'Aucun modèle chargé',
  },
  models: {
    title: 'Modèles',
    open: 'Modèles',
    back: 'Retour aux conversations',
    mine: 'Mes modèles',
    discover: 'Découvrir',
    cancel: 'Annuler',
    formats: {
      gguf: 'GGUF',
      safetensors: 'Safetensors',
    },
    fileCount: (count) => (count === 1 ? '1 fichier' : `${count} fichiers`),
    importFile: 'Importer un fichier GGUF…',
    importFolder: 'Importer un dossier safetensors…',
    downloadsTitle: 'Téléchargements',
    onThisComputer: 'Sur cet ordinateur',
    noModels:
      'Aucun modèle pour l’instant. Trouvez-en un dans Découvrir, ou importez un fichier GGUF ou le dossier d’un modèle safetensors que vous avez déjà.',
    downloadedFrom: (repository) => `Téléchargé depuis ${repository}`,
    importedFrom: (folder) => `Importé depuis ${folder}`,
    licence: (licence) => `Licence : ${licence}`,
    noLicence: 'Aucune licence déclarée',
    inUse: 'En cours d’utilisation',
    missing: 'Introuvable',
    use: 'Utiliser',
    useNamed: (name) => `Utiliser ${name}`,
    remove: 'Retirer',
    removeNamed: (name) => `Retirer ${name}`,
    removeQuestion: (name) => `Retirer ${name} ?`,
    removeDeletes: (size) => `Ses fichiers seront supprimés de votre disque (${size} libérés).`,
    removeForgets: 'Ses fichiers restent où ils sont ; LibrIA les oublie seulement.',
    inUseCannotRemove: 'Chargez un autre modèle avant de retirer celui-ci.',
    runsWith: 'Réglages du modèle en cours d’utilisation',
    contextWindow: 'Fenêtre de contexte',
    tokens: (count) => `${count} tokens`,
    shortened: (trained) => `réduite pour tenir en mémoire : il peut en lire ${trained}`,
    longestReply: 'Réponse la plus longue',
    settings: {
      temperature: 'Température',
      top_k: 'Top-k',
      top_p: 'Top-p',
      min_p: 'Min-p',
    },
    sources: {
      user: 'votre choix',
      model: 'recommandée par le modèle',
      default: 'valeur habituelle',
    },
    progress: (done, total) => `${done} sur ${total}`,
    remaining: (duration) => `encore ${duration} environ`,
    queued: 'En attente',
    paused: 'En pause',
    failed: 'Échec',
    stopped: 'Arrêté :',
    pause: 'Pause',
    pauseNamed: (file) => `Mettre en pause ${file}`,
    resume: 'Reprendre',
    resumeNamed: (file) => `Reprendre ${file}`,
    resumeAt: (percent) => `Reprendre (${percent})`,
    retry: 'Réessayer',
    retryNamed: (file) => `Réessayer ${file}`,
    cancelNamed: (file) => `Annuler le téléchargement de ${file}`,
    indicator: (percent) => `Téléchargement : ${percent}`,
    indicatorFailed: 'Un téléchargement a échoué',
    notEnoughSpace: (needed, available) =>
      `Pas assez de place sur le disque : il faut ${needed} libres et il en reste ${available}. Libérez de la place, ou retirez des modèles dont vous ne vous servez plus.`,
    rateLimitedFor: (wait) =>
      `Hugging Face limite les requêtes pour l’instant. Réessayez dans ${wait}.`,
    notEnoughMemory: (needed, available) =>
      `Pas assez de mémoire libre pour charger ce modèle : il lui faut au moins ${needed} et il y en a ${available}. Fermez d’autres programmes, ou choisissez un modèle plus petit.`,
    missingFile: (name) =>
      `Il manque le fichier ${name} dans le dossier de ce modèle. Téléchargez à nouveau le modèle.`,
    unsupportedArchitecture: (name) =>
      `LibrIA ne sait pas encore faire tourner ce type de modèle : son architecture (${name}) n’est pas prise en charge.`,
    unsupportedQuantization: (name) =>
      `LibrIA ne sait pas lire les poids de ce modèle : leur forme (type ${name}) est inconnue du moteur. Choisissez une autre version du modèle.`,
    loadFailed:
      'Le moteur n’a pas pu charger ce modèle. Les détails techniques disent ce qu’il a rencontré.',
    search: 'Chercher sur Hugging Face',
    searchPlaceholder: 'Nom du modèle : qwen, llama, mistral…',
    formatFilter: 'Format',
    allFormats: 'Tous les formats',
    popular: 'Les plus téléchargés',
    results: (text) => `Résultats pour « ${text} »`,
    noResults: (text) => `Aucun modèle ne correspond à « ${text} ».`,
    searching: 'Recherche…',
    moreResults: 'Plus de résultats',
    by: (author) => `par ${author}`,
    downloads: (count) => `${count} téléchargements`,
    gated: 'Accès restreint',
    gatedHint: 'Son éditeur demande d’accepter ses conditions sur Hugging Face.',
    gatedToOpen:
      'Ouvrez-le pour le savoir : LibrIA demande alors à Hugging Face si votre compte y a accès.',
    openSettings: 'Ouvrir les réglages',
    readTerms: 'Lire les conditions sur la page du modèle',
    architecture: (architecture) => `Architecture : ${architecture}`,
    notJudged: 'Non vérifié',
    notJudgedHint:
      'Hugging Face n’en dit pas assez pour savoir si LibrIA peut l’utiliser : LibrIA le vérifiera avant ou pendant le téléchargement.',
    reasonIn: (format, reason) => `${format} : ${reason}`,
    reasons: {
      companion_file: 'Fichier qui accompagne un modèle, pas un modèle',
      incomplete_model: 'Un fichier que LibrIA doit lire manque, ou porte un nom inhabituel',
      missing_model_file: 'Un fichier que LibrIA doit lire manque, ou porte un nom inhabituel',
      damaged_file: 'Fichier abîmé',
      not_chat_model: 'Pas un modèle de conversation',
      unsupported_architecture: 'Architecture non prise en charge',
      unsupported_quantization: 'Poids d’une forme que LibrIA ne sait pas lire',
      missing_chat_template: 'Sans gabarit de conversation : sans doute un modèle de base',
      unsupported_chat_template: 'Gabarit de conversation non pris en charge',
      token_missing: 'Accès restreint : il faut un jeton de votre compte Hugging Face',
      token_refused: 'Accès restreint : Hugging Face refuse votre jeton',
      terms_not_accepted: 'Accès restreint : votre compte n’a pas accepté ses conditions',
      not_enough_memory: 'Trop gros pour cet ordinateur',
    },
    missingFileShort: (name) => `Modèle incomplet : il manque ${name}`,
    unsupportedArchitectureShort: (name) => `Architecture ${name} non prise en charge`,
    unsupportedQuantizationShort: (name) =>
      `Poids d’une forme que LibrIA ne sait pas lire (type ${name})`,
    tooLargeForComputer: (needed, total) =>
      `Trop gros pour cet ordinateur : il lui faut au moins ${needed} de mémoire, et il y en a ${total} en tout`,
    warnings: {
      very_coarse_quantization:
        'Moins de 2 bits par poids : il peut répondre n’importe quoi, ou ne rien répondre.',
      coarse_quantization: 'Environ 2 bits par poids : ses réponses peuvent être mauvaises.',
      reasoning_model: 'Modèle de raisonnement : il réfléchit avant de répondre.',
    },
    tryAgain: 'Réessayer',
    backToResults: 'Résultats',
    viewOnHub: 'Voir sur Hugging Face',
    memoryHint: (memory) => `Indication pour les ${memory} de mémoire libre`,
    memoryUnknown: 'La mémoire libre est inconnue : pas d’indication.',
    readingFiles: 'Lecture des fichiers…',
    noFiles: 'Ce dépôt n’a aucun modèle que LibrIA sait télécharger.',
    quality: {
      very_coarse: 'Très compressé',
      coarse: 'Fortement compressé',
      balanced: 'Équilibré',
      fine: 'Précis',
      unquantized: 'Non quantifié',
    },
    qualityHint: {
      very_coarse: 'Moins de 2 bits par poids : les plus petits fichiers, et les pires réponses.',
      coarse: 'Environ 2 bits par poids : un petit fichier, dont les réponses peuvent souffrir.',
      balanced: 'Environ 3 ou 4 bits par poids : un bon équilibre entre la taille et les réponses.',
      fine: '5 bits par poids ou plus : des réponses proches de celles du modèle d’origine.',
      unquantized:
        'Ses poids sont gardés sur 16 ou 32 bits chacun : la forme la plus lourde du modèle.',
    },
    suggested: 'Conseillé',
    suggestedHint:
      'Le plus précis de ceux qui tiennent dans la mémoire libre avec une longue conversation, en laissant une réserve aux autres programmes.',
    noneFits: (wanted, available) =>
      `Aucun fichier ne tient à l’aise : le plus petit demande ${wanted} de mémoire libre, et il y en a ${available}. Fermez des programmes, ou choisissez un modèle plus petit.`,
    safetensorsSlower:
      'Un modèle safetensors tourne environ quatre fois plus lentement que le même modèle en fichier GGUF quantifié, et prend plus de mémoire.',
    tooLargeUnquantized: (needed, available) =>
      `Non quantifié, ce modèle demande environ ${needed} de mémoire, et ${available} sont libres : il ne se chargera très probablement pas. Cherchez-en une version GGUF quantifiée, bien plus légère.`,
    noUsableFiles: 'LibrIA ne peut utiliser aucun modèle de ce dépôt.',
    ggufVersions: 'Utiliser une version GGUF',
    ggufVersionsHint:
      'Des versions compressées de ce modèle, selon leurs éditeurs : plus petites, et plus rapides dans LibrIA. Les plus téléchargées d’abord.',
    lookingForVersions: 'Recherche de versions GGUF…',
    noGgufVersion: 'Aucune version GGUF de ce modèle que LibrIA puisse utiliser n’a été trouvée.',
    unusableFiles: (count) =>
      count === 1
        ? 'LibrIA ne peut pas utiliser ce fichier (1)'
        : `LibrIA ne peut pas utiliser ces fichiers (${count})`,
    fit: {
      fits: 'Tient en mémoire',
      tight: 'Juste',
      too_large: 'Trop gros',
    },
    fitHint: {
      fits: 'Le modèle et sa mémoire de travail tiennent dans la mémoire libre.',
      tight:
        'Le modèle tient, avec peu de marge : il peut être lent, et les autres applications en pâtir.',
      too_large:
        'Le modèle dépasse la mémoire libre : il ne se chargerait pas, ou très lentement.',
    },
    download: 'Télécharger',
    downloadNamed: (file) => `Télécharger ${file}`,
    inLibrary: 'Dans mes modèles',
    licenceQuestion: (file) => `Télécharger ${file} ?`,
    licenceIs: (licence) => `Licence : ${licence}`,
    readLicence: 'Lire la licence sur la page du modèle',
    noLicenceDeclared:
      'Ce dépôt ne déclare aucune licence : lisez sa page avant d’utiliser le modèle.',
    readPage: 'Lire la page du modèle',
    notCovered:
      'La licence de LibrIA ne couvre pas les modèles : chacun a la sienne, fixée par son éditeur, et c’est à vous de la respecter.',
    checkingFile: 'Vérification du fichier…',
    cannotUse: (file) => `LibrIA ne peut pas utiliser ${file}`,
    notJudgedExplanation: {
      gguf: 'Rien ne dit encore si LibrIA peut utiliser ce fichier. LibrIA le vérifiera dès ses premiers mégaoctets, et arrêtera le téléchargement s’il est inutilisable.',
      safetensors:
        'Hugging Face n’en dit pas assez pour savoir si LibrIA peut utiliser ce modèle : vous le saurez en le chargeant.',
    },
    accept: (licence) => `J’ai pris connaissance de la licence ${licence} et je m’engage à la respecter.`,
    acceptNoLicence: 'J’ai lu la page du modèle et je m’engage à respecter ses conditions.',
  },
  settings: {
    title: 'Réglages',
    open: 'Réglages',
    backToModels: 'Retour aux modèles',
    account: 'Compte Hugging Face',
    accountIntro:
      'Certains modèles (Llama, Gemma…) demandent d’accepter leurs conditions sur Hugging Face. Avec un jeton de votre compte, LibrIA peut télécharger ceux dont vous avez accepté les conditions.',
    readingAccount: 'Lecture du trousseau…',
    token: 'Jeton',
    checkAndSave: 'Vérifier et enregistrer',
    readOnly: 'Un jeton en lecture seule suffit.',
    createToken: 'Créer un jeton sur Hugging Face',
    kept: 'Le jeton est gardé dans le trousseau de votre système, et envoyé seulement à Hugging Face, seulement pour les modèles en accès restreint.',
    refusedOnSave:
      'Hugging Face refuse ce jeton. Vérifiez que vous l’avez copié en entier, ou créez-en un autre.',
    notSaved: 'Le jeton n’a pas été enregistré.',
    connectedAs: 'Connecté en tant que',
    checkAgain: 'Vérifier à nouveau',
    checking: 'Question à Hugging Face…',
    accepted: 'Hugging Face accepte ce jeton.',
    refusedSince: (name) =>
      `Hugging Face n’accepte plus le jeton de ${name} : il a expiré ou a été révoqué. Collez-en un autre, ou supprimez-le.`,
    cannotReadGated:
      'Ce jeton n’a pas le droit de lire les modèles en accès restreint. Sur Hugging Face, autorisez-le à lire les dépôts publics restreints auxquels vous avez accès, puis vérifiez à nouveau.',
    manageTokens: 'Voir mes jetons sur Hugging Face',
    deleteToken: 'Supprimer le jeton',
    deleteQuestion: 'Supprimer le jeton de cet ordinateur ?',
    deleteForgets: 'LibrIA ne téléchargera plus de modèle en accès restreint.',
    deleteStillValid: 'Le jeton reste valide sur Hugging Face tant que vous ne l’y révoquez pas.',
    cancel: 'Annuler',
  },
  chat: {
    conversation: 'Conversation',
    you: 'Vous',
    assistant: 'LibrIA',
    writing: 'LibrIA écrit…',
    waiting: 'En attente du modèle…',
    thinking: 'LibrIA réfléchit…',
    thinkingFor: (seconds) => `Réfléchit… ${seconds} s`,
    reasoning: 'Réflexion',
    effort: 'Effort de réflexion',
    effortHint:
      'Un effort plus élevé peut mieux répondre aux questions difficiles, mais prend plus de temps.',
    efforts: {
      low: 'Effort faible',
      medium: 'Effort moyen',
      high: 'Effort élevé',
    },
    limit: 'Durée maximale de réflexion',
    limitHint: (tokens) => `Le modèle doit répondre après ${tokens} tokens de réflexion.`,
    limits: {
      short: 'Durée courte',
      medium: 'Durée moyenne',
      long: 'Durée longue',
    },
    skipToAnswer: 'Passer à la réponse',
    answerComing: 'La réponse arrive…',
    interrupted: 'Interrompu avant la fin',
    cutByLength: (tokens) => `Coupée : longueur maximale atteinte (${tokens} tokens).`,
    cutByContext: (tokens) =>
      `Coupée : la conversation remplit la fenêtre du modèle (${tokens} tokens).`,
    windowNotice: 'Longueur de la conversation',
    nearlyFull: (tokens, window) =>
      `Cette conversation occupe ${tokens} des ${window} tokens que le modèle peut lire à la fois : sa prochaine réponse risque d’être coupée.`,
    continue: 'Continuer',
    noReply: 'Pas de réponse.',
    retry: 'Réessayer',
    emptyWithLittleEffort:
      'Le modèle s’est arrêté sans rien répondre. Choisissez un effort de réflexion plus élevé, puis réessayez ; si cela continue, choisissez un modèle plus grand ou moins compressé.',
    emptyWithoutThinking:
      'Le modèle s’est arrêté sans rien répondre. Activez la réflexion, puis réessayez ; si cela continue, choisissez un modèle plus grand ou moins compressé.',
    message: 'Message',
    placeholder: 'Écrivez un message…',
    placeholderNoModel: 'Choisissez un modèle pour commencer à écrire',
    hint: 'Entrée pour envoyer · Maj+Entrée pour aller à la ligne',
    hintGenerating: 'Échap pour arrêter',
    send: 'Envoyer',
    stop: 'Arrêter',
  },
  conversations: {
    list: 'Conversations',
    new: 'Nouvelle conversation',
    newWithShortcut: (keys) => `Nouvelle conversation (${keys})`,
    shortcut: 'Ctrl+N',
    shortcutApple: '⌘N',
    untitled: 'Nouvelle conversation',
    none: 'Aucune conversation pour l’instant.',
    today: 'Aujourd’hui',
    yesterday: 'Hier',
    earlier: 'Plus ancien',
    queued: 'En attente',
    generating: 'Écrit…',
    rename: (title) => `Renommer « ${title} »`,
    titleField: 'Titre',
    delete: (title) => `Supprimer « ${title} »`,
    deleteQuestion: 'Supprimer cette conversation ?',
    deleteForGood: (title) => `« ${title} » sera supprimée définitivement.`,
    deleteStopsReply: 'Sa réponse en cours sera arrêtée.',
    confirmDelete: 'Supprimer',
    cancel: 'Annuler',
  },
  startup: {
    title: 'LibrIA ne peut pas ouvrir ses conversations',
    problems: {
      data_folder: {
        what: 'Le dossier qui doit les contenir ne peut pas être créé :',
        remedy: 'Vérifiez que vous avez le droit d’écrire à cet endroit, puis relancez LibrIA.',
      },
      database: {
        what: 'Le fichier qui les contient ne peut pas être ouvert :',
        remedy:
          'Il est peut-être endommagé, ou écrit par une version plus récente de LibrIA. Pour repartir sans conversation, fermez LibrIA et déplacez ce fichier ailleurs, avec les fichiers voisins dont le nom se termine par -wal et -shm.',
      },
    },
    details: 'Le détail est dans le journal, dans le terminal d’où LibrIA a été lancé.',
  },
  code: {
    copy: 'Copier',
    copied: 'Copié',
    copyFailed: 'Copie impossible',
  },
  common: {
    dismiss: 'Fermer',
    technicalDetails: 'Détails techniques',
  },
  errors: {
    empty_message: 'Écrivez quelque chose avant d’envoyer.',
    invalid_model_path: 'Ce chemin ne désigne pas un fichier de modèle.',
    model_not_found: 'Le fichier ou le dossier du modèle est introuvable ou illisible.',
    unsupported_format: 'Ce n’est ni un fichier GGUF ni le dossier d’un modèle safetensors.',
    incomplete_model:
      'Ce fichier ne contient qu’une partie d’un modèle et ne peut pas discuter seul. Choisissez le fichier principal du modèle : pour un modèle découpé en plusieurs fichiers, le premier, « …-00001-of-… ».',
    companion_file:
      'Ce fichier accompagne un modèle (un projecteur de vision, par exemple) et ne peut pas discuter seul. Choisissez le fichier principal du modèle.',
    damaged_file: 'Le fichier du modèle est abîmé ou incomplet. Téléchargez-le à nouveau.',
    not_chat_model:
      'Ce modèle ne discute pas : il est d’un autre genre, comme un modèle d’embeddings ou de synthèse vocale. Choisissez un modèle « chat » (instruct).',
    missing_model_file:
      'Il manque un fichier dans le dossier de ce modèle. Son nom est dans les journaux : téléchargez à nouveau le modèle.',
    unsupported_architecture:
      'LibrIA ne sait pas encore faire tourner ce type de modèle (son architecture n’est pas prise en charge).',
    unsupported_quantization:
      'LibrIA ne sait pas lire les poids de ce modèle : leur forme est inconnue du moteur. Choisissez une autre version du modèle.',
    not_enough_memory:
      'Pas assez de mémoire libre pour charger ce modèle. Fermez d’autres programmes, ou choisissez un modèle plus petit.',
    no_model_loaded: 'Choisissez d’abord un modèle.',
    context_too_long: 'La conversation est trop longue pour ce modèle.',
    missing_chat_template:
      'Ce modèle n’a pas de gabarit de conversation (chat template). C’est sans doute un modèle de base : choisissez un modèle « chat » (instruct).',
    unsupported_chat_template: 'Le gabarit de conversation de ce modèle n’est pas pris en charge.',
    empty_reply:
      'Le modèle s’est arrêté sans rien répondre. Réessayez ; si cela continue, choisissez un modèle plus grand ou moins compressé.',
    busy: 'Attendez la fin de la tâche en cours.',
    model_in_use: 'Arrêtez ou attendez la fin des réponses en cours avant de changer de modèle.',
    conversation_not_found: 'Cette conversation n’existe plus.',
    storage_failure:
      'Les conversations n’ont pas pu être enregistrées ou lues. Les détails sont dans les journaux.',
    model_not_in_library:
      'Ce modèle n’est pas dans la bibliothèque. Choisissez à nouveau son fichier.',
    library_failure:
      'La bibliothèque de modèles n’a pas pu être enregistrée ou lue. Les détails sont dans les journaux.',
    empty_title: 'Donnez un titre à la conversation.',
    title_too_long: 'Ce titre est trop long.',
    engine_failure: 'Le moteur d’inférence a échoué. Les détails sont dans les journaux.',
    engine_stopped: 'Le moteur d’inférence s’est arrêté. Redémarrez LibrIA.',
    model_loaded: 'Ce modèle est en cours d’utilisation. Chargez-en un autre avant de le retirer.',
    offline:
      'Impossible de joindre Hugging Face. Vérifiez votre connexion à Internet. Vos modèles déjà téléchargés restent utilisables.',
    timed_out: 'Hugging Face ne répond pas. Réessayez dans un moment.',
    rate_limited: 'Hugging Face limite les requêtes pour l’instant. Réessayez dans un moment.',
    repository_not_found: 'Ce dépôt (ou ce fichier) n’existe pas ou est privé.',
    remote_file_not_found: 'Ce dépôt (ou ce fichier) n’existe pas ou est privé.',
    token_missing:
      'Ce modèle est en accès restreint : son éditeur demande d’accepter ses conditions sur Hugging Face. Pour le télécharger, acceptez-les avec votre compte, puis donnez à LibrIA un jeton de ce compte dans les réglages.',
    token_refused:
      'Ce modèle est en accès restreint, et Hugging Face refuse votre jeton : il a expiré, a été révoqué, ou n’a pas le droit de lire ces modèles. Vérifiez-le dans les réglages.',
    terms_not_accepted:
      'Ce modèle est en accès restreint, et votre compte Hugging Face n’y a pas encore accès. Acceptez les conditions sur la page du modèle, puis réessayez ; certains éditeurs répondent eux-mêmes à chaque demande, ce qui peut prendre du temps.',
    invalid_token:
      'Ce texte ne peut pas être un jeton. Copiez à nouveau le jeton, en entier, depuis Hugging Face.',
    keychain_unavailable:
      'Aucun trousseau du système ne répond, et LibrIA ne garde un jeton nulle part ailleurs. Sous Linux, installez et démarrez-en un (GNOME Keyring ou KWallet, par exemple), puis relancez LibrIA.',
    keychain_locked: 'Le trousseau du système est verrouillé. Déverrouillez-le, puis réessayez.',
    keychain_failure:
      'Le trousseau du système a échoué. Les détails sont dans les journaux.',
    catalogue_unavailable:
      'Hugging Face n’a pas répondu comme prévu. Les détails sont dans les journaux.',
    network_failure:
      'La connexion a été coupée. Ce qui a été reçu est gardé : « Réessayer » reprend là où le téléchargement s’est arrêté.',
    download_storage_failure:
      'Le fichier n’a pas pu être écrit sur le disque. Les détails sont dans les journaux.',
    not_enough_disk_space:
      'Pas assez de place sur le disque. Libérez de la place, ou retirez des modèles dont vous ne vous servez plus.',
    checksum_mismatch:
      'Le fichier reçu est abîmé (sa somme de contrôle ne correspond pas) et a été supprimé. Réessayez.',
    internal: 'Une erreur inattendue s’est produite.',
  },
}
